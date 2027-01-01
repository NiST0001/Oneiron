import { DatabaseSync } from 'node:sqlite'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { appendAggregate, readAggregate, saveAggregate } from '../../../src/main/usage-aggregate'
import { zeroUsage, type LedgerDocument, type LedgerReceipt } from '../../../src/main/usage-ledger-store'
import type { UsageOverview } from '../../../src/shared/usage-overview'

let db: DatabaseSync
const at = Date.parse('2024-03-30T12:00:00Z')
const price = 0.0000000123456789
const usage = (n: number) => ({ ...zeroUsage(), output: n, reasoning: n, total: n, costUsd: n * price })
const data: LedgerDocument = { version: 1, revision: 2, collectedAt: at,
  sessions: ['b', 'a', 'c'].map(id => ({ id, cwd: id === 'b' ? '/b' : '/a', createdAt: at, aliases: [], receipts: [] })) }
const overview: UsageOverview = {
  revision: 1, collectedAt: 0, firstRecordAt: Date.parse('2024-02-28'), sessions: 3, projects: 2, records: 5,
  totals: usage(15), byProject: [{ cwd: '/a', sessions: 2, usage: usage(11) }, { cwd: '/b', sessions: 1, usage: usage(4) }],
  byModel: [{ source: 'model', provider: 'p', modelId: 'm', usage: usage(11) }, { source: 'tool-summary', usage: usage(4) }],
  daily: [], coverage: { discoveredSessions: 3, collectedSessions: 2, unavailableSessions: 0, unresolvedSessions: 1,
    limitReached: false }, warnings: ['unresolved-lineage', 'incomplete-history']
}

function save() {
  const records = new Map<string, LedgerReceipt>()
  const sessions = new Map<string, string>()
  function add(date: string, n: number, id: string, cwd = '/a') {
    const entry = String(n)
    records.set(entry, { entry, digest: entry, at: Date.parse(date), cwd, usage: usage(n),
      ...(cwd === '/a' ? { source: 'model', provider: 'p', modelId: 'm' } : { source: 'tool-summary' }) })
    sessions.set(entry, id)
  }
  add('2024-02-28', 1, 'a')
  add('2024-02-29T03:01:00Z', 2, 'a')
  add('2024-03-30T23:59:59.999Z', 3, 'a')
  add('2024-02-29T04:00:00Z', 4, 'b', '/b')
  add('2024-03-31', 5, 'b')
  saveAggregate(db, data, records, sessions, overview)
}

beforeEach(() => {
  vi.useFakeTimers({ now: at })
  db = new DatabaseSync(':memory:')
})
afterEach(() => {
  db.close()
  vi.useRealTimers()
})

describe('published usage aggregate', () => {
  it('keeps old databases read-only and replaces the day index with the enclosing transaction', () => {
    db.exec('PRAGMA query_only = ON')
    expect(readAggregate(db)).toBeNull()
    db.exec('PRAGMA query_only = OFF; BEGIN IMMEDIATE')
    save()
    db.exec('COMMIT; BEGIN IMMEDIATE')
    saveAggregate(db, { ...data, revision: 3 }, new Map(), new Map(), { ...overview, records: 0 })
    expect(readAggregate(db, { year: '2024' })).toMatchObject({ revision: 3, records: 0, daily: [] })
    db.exec('ROLLBACK; PRAGMA query_only = ON')
    const all = readAggregate(db)!
    expect(all).toMatchObject({ revision: 2, collectedAt: at, records: 5, sessions: 3, totals: usage(15),
      byProject: overview.byProject, byModel: overview.byModel })
    expect(all.daily.map(day => day.date)).toEqual(['2024-03-30'])
    vi.setSystemTime(Date.parse('2024-03-31'))
    expect(readAggregate(db)!.daily.map(day => day.date)).toEqual(['2024-03-30', '2024-03-31'])
  })

  it('updates only touched dates, preserves model ties, and counts migrated sessions per period', () => {
    save()
    db.exec(`CREATE TRIGGER untouched BEFORE INSERT ON usage_days WHEN NEW.day = ${Date.parse('2024-03-31')}
      BEGIN SELECT RAISE(ABORT, 'rewrote untouched date'); END; BEGIN IMMEDIATE`)
    const next = { ...data, revision: 3, collectedAt: at + 1 }
    const receipt: LedgerReceipt = { entry: '6', digest: '6', at, cwd: '/new', source: 'model',
      provider: 'p', modelId: 'new', usage: usage(4) }
    expect(appendAggregate(db, next, 2, [
      { session: 'c', receipt },
      { session: 'c', receipt: { ...receipt, entry: '7', modelId: 'm', usage: usage(1) } },
      { session: 'a', receipt: { ...receipt, entry: '8', modelId: 'm', usage: usage(2), at: Date.parse('2023-12-31') } }
    ])).toBe(true)
    const all = readAggregate(db)!
    expect(all).toMatchObject({ revision: 3, collectedAt: at + 1, records: 8, sessions: 3, projects: 3,
      firstRecordAt: Date.parse('2023-12-31'), totals: { total: 22, reasoning: 22 },
      byProject: [{ cwd: '/a', sessions: 2 }, { cwd: '/new', sessions: 0, usage: { total: 7 } }, { cwd: '/b', sessions: 1 }],
      coverage: overview.coverage, warnings: overview.warnings })
    expect(all.totals.costUsd).toBeCloseTo(price * 22, 20)
    expect(all.byModel.map(model => model.modelId)).toEqual(['m', 'new', undefined])
    expect(all.byModel[1]).toEqual({ source: 'model', provider: 'p', modelId: 'new', usage: usage(4) })
    expect(all.availableYears).toEqual(['2024', '2023'])
    expect(readAggregate(db, { date: '2024-03-30' })).toMatchObject({ records: 3, sessions: 2, totals: { total: 8 },
      byProject: [{ cwd: '/new', sessions: 1 }, { cwd: '/a', sessions: 1 }], byModel: [{ modelId: 'new' }, { modelId: 'm' }] })
    expect(readAggregate(db, { month: '2024-02', startDay: 31 })).toMatchObject({ records: 5, sessions: 3,
      totals: { total: 14 }, byModel: [{ modelId: 'm' }, { modelId: 'new' }, { source: 'tool-summary' }] })
    expect(readAggregate(db, { year: '2023' })).toMatchObject({ records: 1, sessions: 1, totals: usage(2) })
    db.exec('ROLLBACK')
    expect(readAggregate(db)).toMatchObject({ revision: 2, records: 5, availableYears: ['2024'] })
  })

  it('leaves missing, stale or conflicted snapshots for a complete rebuild', () => {
    const next = { ...data, revision: 3 }
    expect(appendAggregate(db, next, 2, [])).toBe(false)
    save()
    expect(appendAggregate(db, next, 1, [])).toBe(false)
    expect(readAggregate(db)?.revision).toBe(2)
    saveAggregate(db, data, new Map(), new Map(), { ...overview, byModel: [], coverage: { ...overview.coverage, hasConflicts: true } })
    expect(appendAggregate(db, next, 2, [])).toBe(false)
    db.exec('DROP TABLE usage_days')
    expect(appendAggregate(db, next, 2, [])).toBe(false)
    expect(readAggregate(db)).toBeNull()
  })

  it('projects UTC cycles, individual dates and years from the same canonical session identities', () => {
    save()
    db.exec('PRAGMA query_only = ON')
    const cycle = readAggregate(db, { month: '2024-02', startDay: 31 })!
    expect(cycle).toMatchObject({ firstRecordAt: Date.parse('2024-02-29T03:01:00Z'), records: 3, sessions: 2,
      projects: 2, period: { startAt: Date.parse('2024-02-29'), endAt: Date.parse('2024-03-31') },
      coverage: overview.coverage, warnings: overview.warnings, totals: { total: 9, reasoning: 9 },
      byProject: [{ cwd: '/a', sessions: 1, usage: { total: 5 } }, { cwd: '/b', sessions: 1, usage: { total: 4 } }],
      byModel: [{ source: 'model', provider: 'p', modelId: 'm', usage: { total: 5 } }, { source: 'tool-summary', usage: usage(4) }] })
    expect(cycle.totals.costUsd).toBeCloseTo(price * 9, 20)
    expect(cycle.availableMonths).toEqual(['2024-03', '2024-02', '2024-01'])
    expect(cycle.availableDates).toEqual(['2024-03-31', '2024-03-30', '2024-02-29', '2024-02-28'])
    expect(cycle.availableYears).toEqual(['2024'])
    expect(readAggregate(db, { date: '2024-02-29' })).toMatchObject({ records: 2, sessions: 2, totals: { total: 6 } })
    expect(readAggregate(db, { year: '2024' })).toMatchObject({ records: 5, sessions: 2, totals: { total: 15 } })
    expect(readAggregate(db, { year: '2023' })).toMatchObject({ firstRecordAt: null, daily: [], sessions: 0,
      byProject: [], byModel: [], totals: zeroUsage(), availableDates: cycle.availableDates })
  })
})
