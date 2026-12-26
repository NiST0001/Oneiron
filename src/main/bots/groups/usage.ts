import type { DatabaseSync } from 'node:sqlite'
import type { GroupUsagePage } from '../../../shared/desktop-protocol/bot-groups'

// A known zero and an unpriced call must remain distinct even after a retry.
const KNOWN = 1, UNKNOWN = 2
type Amount = { tokens: number; cost: number; flags: number }
type Totals = { tokens: number; cost: number | null; partial?: boolean }
type Details = { members: (Totals & { botId: string })[]; rounds: (Totals & { userSeq: number; round: number })[] }

const PAGE = 8
const SUM = `coalesce(sum(tokens),0) AS tokens, total(cost) AS cost,
  coalesce(max(flags&1)|max(flags&2),0) AS flags`

function totals({ tokens, cost, flags }: Amount): Totals {
  return { tokens, cost: flags === UNKNOWN ? null : cost, ...(flags === (KNOWN | UNKNOWN) && { partial: true }) }
}

function breakdown<K extends 'members' | 'rounds'>(db: DatabaseSync, view: K) {
  const keys = view === 'members' ? 'botId' : 'userSeq,round'
  const order = view === 'members' ? keys : 'userSeq DESC,round DESC'
  const source = `FROM group_usage WHERE room=? GROUP BY ${keys}`
  const count = db.prepare(`SELECT count(*) AS n FROM (SELECT 1 ${source})`)
  const query = db.prepare(`SELECT ${keys},${SUM} ${source} ORDER BY ${order} LIMIT ? OFFSET ?`)
  return {
    pages: (id: string) => Math.ceil(Number(count.get(id)!.n) / PAGE),
    read(id: string, page?: number) {
      return query.all(id, page === undefined ? -1 : PAGE, (page ?? 0) * PAGE).map(row => {
        const { tokens, cost, flags, ...identity } = row
        return { ...identity, ...totals({ tokens, cost, flags } as Amount) }
      }) as Details[K]
    }
  }
}

type CachedUsage = { total: Amount; details?: Details; pages: Partial<Record<GroupUsagePage['view'], number>> }

/** Budget checks read a running total. The desktop requests just one visible page. */
export class GroupUsage {
  private cache = new Map<string, CachedUsage>()
  private readonly insert
  private readonly exists
  private readonly aggregate
  private readonly views

  constructor(db: DatabaseSync) {
    db.exec(`CREATE TABLE IF NOT EXISTS group_usage (
      room TEXT REFERENCES rooms(id) ON DELETE CASCADE, userSeq INTEGER, round INTEGER,
      botId TEXT, tokens INTEGER NOT NULL, cost REAL NOT NULL, flags INTEGER NOT NULL DEFAULT 1,
      PRIMARY KEY(room,userSeq,round,botId)) WITHOUT ROWID`)
    // Legacy rows only retained the numeric amount.
    if (!db.prepare('PRAGMA table_info(group_usage)').all().some(row => row.name === 'flags')) {
      db.exec('ALTER TABLE group_usage ADD COLUMN flags INTEGER NOT NULL DEFAULT 1')
    }
    this.insert = db.prepare(`INSERT INTO group_usage VALUES(?,?,?,?,?,?,?)
      ON CONFLICT(room,userSeq,round,botId) DO UPDATE SET tokens=tokens+excluded.tokens,
      cost=cost+excluded.cost, flags=flags|excluded.flags`)
    this.exists = db.prepare('SELECT 1 FROM rooms WHERE id=?')
    this.aggregate = db.prepare(`SELECT ${SUM} FROM group_usage WHERE room=?`)
    this.views = { members: breakdown(db, 'members'), rounds: breakdown(db, 'rounds') }
  }

  record(id: string, userSeq: number, round: number, botId: string, usage: { tokens: number; cost?: number | null; partial?: boolean }) {
    const flags = usage.cost == null ? UNKNOWN : usage.partial ? KNOWN | UNKNOWN : KNOWN
    const delta = { tokens: usage.tokens, cost: usage.cost ?? 0, flags }
    this.insert.run(id, userSeq, round, botId, delta.tokens, delta.cost, flags)
    const room = this.cache.get(id)
    if (room) {
      room.total.tokens += delta.tokens
      room.total.cost += delta.cost
      room.total.flags |= flags
      room.details = undefined
      room.pages = {}
    }
  }

  forget(id: string) { this.cache.delete(id) }

  private load(id: string): CachedUsage {
    const cached = this.cache.get(id)
    if (cached && this.exists.get(id)) return cached
    const room = { total: this.aggregate.get(id) as Amount, pages: {} }
    this.cache.set(id, room)
    return room
  }

  cost(id: string): number { return this.load(id).total.cost }

  summary(id: string, details?: true): Totals & Details
  summary<K extends GroupUsagePage['view']>(id: string, details: { view: K; page: number }): Totals & GroupUsagePage & { pages: number; entries: Details[K] }
  summary(id: string, details: boolean | GroupUsagePage): Totals
  summary(id: string, details: boolean | GroupUsagePage = true) {
    const room = this.load(id)
    const sum = totals(room.total)
    if (!details) return sum
    if (details === true) {
      // Older clients expect both full lists, with rounds in chronological order.
      room.details ??= { members: this.views.members.read(id), rounds: this.views.rounds.read(id).reverse() }
      return { ...sum, ...room.details }
    }
    const { view, page } = details
    const query = this.views[view]
    const pages = room.pages[view] ??= query.pages(id)
    return { ...sum, view, page, pages, entries: query.read(id, page) }
  }
}
