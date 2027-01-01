import type { DatabaseSync } from 'node:sqlite'
import type { TokenUsage } from '../shared/operations'
import type { UsageModelTotals, UsageOverview, UsageOverviewQuery } from '../shared/usage-overview'
import { cycleMonth, usageDayPeriod, usagePeriod, usageYearPeriod, validateUsageOverviewQuery } from '../shared/usage-period'
import { addUsage, zeroUsage, type LedgerDocument, type LedgerReceipt } from './usage-ledger-store'

const DAY = 86_400_000
const midnight = (at: number): number => Math.floor(at / DAY) * DAY
const dateOf = (at: number): string => new Date(at).toISOString().slice(0, 10)
type Project = { usage: TokenUsage; sessions: Set<string> }
type Order = { root?: number; order: number }
type Model = UsageModelTotals & Order
type Snapshot = Omit<UsageOverview, 'byModel'> & { byModel: Model[] }
type Day = {
  usage: TokenUsage
  first: number
  records: number
  projects: Map<string, Project>
  models: Map<string, Model>
}
type Breakdown = { projects: [string, TokenUsage, string[]][]; models: [string, Model][] }

function project(map: Map<string, Project>, cwd: string): Project {
  let value = map.get(cwd)
  if (!value) {
    value = { usage: zeroUsage(), sessions: new Set() }
    map.set(cwd, value)
  }
  return value
}

const modelKey = ({ source, provider, modelId }: UsageModelTotals): string => JSON.stringify([source, provider, modelId])
const compareOrder = (a: Order, b: Order) => (a.root ?? 0) - (b.root ?? 0) || a.order - b.order
const compareModels = (a: Model, b: Model) => b.usage.costUsd - a.usage.costUsd || compareOrder(a, b)
const compareProjects = (a: UsageOverview['byProject'][number], b: UsageOverview['byProject'][number]) =>
  b.usage.costUsd - a.usage.costUsd || a.cwd.localeCompare(b.cwd)
const publicModel = ({ root: _root, order: _order, ...model }: Model): UsageModelTotals => model

function addModel(models: Map<string, Model>, key: string, receipt: UsageModelTotals, position: Order): void {
  let item = models.get(key)
  if (!item) {
    const { source, provider, modelId } = receipt
    item = { source, ...(provider ? { provider, modelId } : {}), usage: zeroUsage(), root: position.root, order: position.order }
    models.set(key, item)
  } else if (compareOrder(position, item) < 0) {
    item.root = position.root
    item.order = position.order
  }
  addUsage(item.usage, receipt.usage)
}

function addDay(day: Day | undefined, session: string, receipt: LedgerReceipt, key: string, position: Order): Day {
  day ??= { usage: zeroUsage(), first: receipt.at, records: 0, projects: new Map(), models: new Map() }
  day.first = Math.min(day.first, receipt.at)
  day.records++
  addUsage(day.usage, receipt.usage)
  const item = project(day.projects, receipt.cwd)
  item.sessions.add(session)
  addUsage(item.usage, receipt.usage)
  addModel(day.models, key, receipt, position)
  return day
}

function writeDays(db: DatabaseSync, days: Map<number, Day>): void {
  const put = db.prepare('INSERT OR REPLACE INTO usage_days(day, first, records, usage, breakdown) VALUES (?, ?, ?, ?, ?)')
  for (const [at, day] of days) {
    const breakdown: Breakdown = {
      projects: Array.from(day.projects, ([cwd, value]) => [cwd, value.usage, [...value.sessions]]),
      models: [...day.models]
    }
    put.run(at, day.first, day.records, JSON.stringify(day.usage), JSON.stringify(breakdown))
  }
}

function publish(db: DatabaseSync, data: LedgerDocument, body: Snapshot, days: number[]): void {
  body.revision = data.revision
  body.collectedAt = data.collectedAt
  db.prepare('INSERT OR REPLACE INTO usage_aggregate(id, body, days) VALUES (1, ?, ?)')
    .run(JSON.stringify(body), JSON.stringify(days))
}

/** Publish the all-time projection and its UTC day index in the ledger's write transaction. */
export function saveAggregate(db: DatabaseSync, data: LedgerDocument, records: Map<string, LedgerReceipt>,
  recordSessions: Map<string, string>, overview: UsageOverview): void {
  const index = aggregateIndex(data)
  for (const [key, receipt] of records) index.add(recordSessions.get(key)!, receipt)
  index.save(db, overview)
}

export function aggregateIndex(data: LedgerDocument) {
  const days = new Map<number, Day>()
  // resolveLineage visits roots in reverse insertion order. Appends to an earlier
  // root still precede every later root, even when their costs tie after a refresh.
  const roots = new Map<string, number>()
  const parents = new Map<string, string>()
  data.sessions.forEach((session, i) => {
    if (session.parentId) parents.set(session.id, session.parentId)
    else roots.set(session.id, -i)
  })
  const positions = new Map<string, Order>()
  let order = 0
  function add(session: string, receipt: LedgerReceipt) {
    if (!roots.has(session)) {
      let id = session
      while (!roots.has(id) && parents.has(id)) id = parents.get(id)!
      roots.set(session, roots.get(id) ?? 0)
    }
    const position = { root: roots.get(session), order: order++ }
    const model = modelKey(receipt)
    if (!positions.has(model)) positions.set(model, position)
    const at = midnight(receipt.at)
    days.set(at, addDay(days.get(at), session, receipt, model, position))
  }

  function save(db: DatabaseSync, overview: UsageOverview) {
    db.exec(`CREATE TABLE IF NOT EXISTS usage_aggregate(id INTEGER PRIMARY KEY, body TEXT NOT NULL, days TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS usage_days(day INTEGER PRIMARY KEY, first INTEGER NOT NULL, records INTEGER NOT NULL,
      usage TEXT NOT NULL, breakdown TEXT NOT NULL);
    DELETE FROM usage_days;`)
    writeDays(db, days)
    publish(db, data, {
      ...overview, byModel: overview.byModel.map(model => ({ ...model, ...positions.get(modelKey(model))! })),
      daily: [], availableDates: undefined, availableMonths: undefined, availableYears: undefined
    }, [...days.keys()])
  }
  return { add, save }
}

function snapshot(db: DatabaseSync): { body: Snapshot; days: number[] } | null {
  const tables = db.prepare("SELECT count(*) AS n FROM sqlite_schema WHERE type = 'table' AND name IN ('usage_aggregate', 'usage_days')").get()
  if (tables?.n !== 2) return null
  const row = db.prepare('SELECT body, days FROM usage_aggregate WHERE id = 1').get()
  return row ? { body: JSON.parse(String(row.body)), days: JSON.parse(String(row.days)) } : null
}

/** Caller supplies only canonical additions from unchanged, independent sessions. */
export function appendAggregate(db: DatabaseSync, data: LedgerDocument, previousRevision: number,
  additions: Array<{ session: string; receipt: LedgerReceipt }>): boolean {
  const saved = snapshot(db)
  if (!saved || saved.body.revision !== previousRevision || saved.body.coverage.hasConflicts
    || saved.body.sessions !== data.sessions.length || saved.body.byModel.some(model => model.root === undefined)) return false
  const { body } = saved
  const ranks = new Map<string, number>()
  const parents = new Set<string>()
  for (const [i, session] of data.sessions.entries()) {
    if (session.aliases.some(alias => alias.conflict)) return false
    if (session.parentId) parents.add(session.parentId)
    if (!session.parent) ranks.set(session.id, -i)
  }
  const projects = new Map(body.byProject.map(item => [item.cwd, item]))
  const models = new Map(body.byModel.map(item => [modelKey(item), item]))
  const dates = new Set(saved.days)
  const changed = new Map<number, Day>()
  const select = db.prepare('SELECT first, records, usage, breakdown FROM usage_days WHERE day = ?')
  for (const { session, receipt } of additions) {
    const root = ranks.get(session)
    if (root === undefined || parents.has(session)) return false
    const at = midnight(receipt.at)
    let day = changed.get(at)
    if (!day && dates.has(at)) {
      const row = select.get(at)
      if (!row) return false
      const breakdown: Breakdown = JSON.parse(String(row.breakdown))
      day = {
        first: Number(row.first), records: Number(row.records), usage: JSON.parse(String(row.usage)),
        projects: new Map(breakdown.projects.map(([cwd, usage, ids]) => [cwd, { usage, sessions: new Set(ids) }])),
        models: new Map(breakdown.models)
      }
    }
    const key = modelKey(receipt)
    const position = { root, order: body.records++ }
    changed.set(at, addDay(day, session, receipt, key, position))
    dates.add(at)
    body.firstRecordAt = Math.min(body.firstRecordAt ?? Infinity, receipt.at)
    addUsage(body.totals, receipt.usage)
    // All-time session counts belong to session headers; a migrated receipt
    // can introduce a new cwd without moving its original session.
    let item = projects.get(receipt.cwd)
    if (!item) {
      item = { cwd: receipt.cwd, usage: zeroUsage(), sessions: 0 }
      projects.set(receipt.cwd, item)
    }
    addUsage(item.usage, receipt.usage)
    addModel(models, key, receipt, position)
  }
  body.projects = projects.size
  body.byProject = [...projects.values()].sort(compareProjects)
  body.byModel = [...models.values()].sort(compareModels)
  writeDays(db, changed)
  publish(db, data, body, [...dates])
  return true
}

/** The caller holds one read snapshot. Old ledgers stay untouched until publication. */
export function readAggregate(db: DatabaseSync, query?: UsageOverviewQuery): UsageOverview | null {
  const { startDay = 1, year, month, date } = validateUsageOverviewQuery(query) ?? {}
  const saved = snapshot(db)
  if (!saved) return null
  const { body, days } = saved
  const result: UsageOverview = { ...body, byModel: [] }
  const today = midnight(Date.now())
  days.push(today)
  result.availableDates = [...new Set(days.map(dateOf))].sort().reverse()
  result.availableYears = [...new Set(result.availableDates.map(day => day.slice(0, 4)))]
  result.availableMonths = [...new Set(days.map(day => cycleMonth(day, startDay)))].sort().reverse()
  const period = year ? usageYearPeriod(year, startDay) : date ? usageDayPeriod(date, startDay)
    : month ? usagePeriod(month, startDay) : undefined
  if (!period) {
    result.byModel = body.byModel.map(publicModel)
    const recent = db.prepare('SELECT day, usage FROM usage_days WHERE day >= ? AND day <= ? ORDER BY day')
    for (const day of recent.iterate(today - 29 * DAY, today)) {
      result.daily.push({ date: dateOf(Number(day.day)), usage: JSON.parse(String(day.usage)) })
    }
    return result
  }

  const sessions = new Set<string>()
  const projects = new Map<string, Project>()
  const models = new Map<string, Model>()
  result.period = period
  result.totals = zeroUsage()
  result.firstRecordAt = null
  result.records = 0
  const selected = db.prepare('SELECT * FROM usage_days WHERE day >= ? AND day < ? ORDER BY day')
  for (const day of selected.iterate(period.startAt, period.endAt)) {
    const usage: TokenUsage = JSON.parse(String(day.usage))
    result.daily.push({ date: dateOf(Number(day.day)), usage })
    addUsage(result.totals, usage)
    result.records += Number(day.records)
    result.firstRecordAt = Math.min(result.firstRecordAt ?? Infinity, Number(day.first))
    const breakdown: Breakdown = JSON.parse(String(day.breakdown))
    for (const [cwd, amount, ids] of breakdown.projects) {
      const item = project(projects, cwd)
      addUsage(item.usage, amount)
      for (const id of ids) {
        sessions.add(id)
        item.sessions.add(id)
      }
    }
    for (const [key, model] of breakdown.models) addModel(models, key, model, model)
  }
  result.sessions = sessions.size
  result.projects = projects.size
  result.byProject = Array.from(projects, ([cwd, item]) => ({ cwd, usage: item.usage, sessions: item.sessions.size }))
    .sort(compareProjects)
  result.byModel = [...models.values()].sort(compareModels).map(publicModel)
  return result
}
