import { DatabaseSync } from 'node:sqlite'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { GroupUsage } from '../../../../src/main/bots/groups/usage'

let db: DatabaseSync
beforeEach(() => {
  db = new DatabaseSync(':memory:')
  db.exec("CREATE TABLE rooms(id TEXT PRIMARY KEY); INSERT INTO rooms VALUES('a'),('b')")
})
afterEach(() => db.close())

it('keeps unpriced receipts separate from known zeroes across retries and reloads', () => {
  const usage = new GroupUsage(db)
  usage.record('a', 12, 2, 'y', { tokens: 4 })
  expect(usage.cost('a')).toBe(0)
  expect(usage.summary('a', false)).toEqual({ tokens: 4, cost: null })
  const first = usage.summary('a')
  expect(first.members).toEqual([{ botId: 'y', tokens: 4, cost: null }])
  expect(usage.summary('a').rounds).toBe(first.rounds)
  usage.record('a', 12, 2, 'y', { tokens: 2, cost: 0 })
  usage.record('a', 3, 1, 'x', { tokens: 1, cost: 0.25 })
  usage.record('a', 12, 1, 'z', { tokens: 3 })
  const expected = {
    tokens: 10, cost: 0.25, partial: true,
    members: [{ botId: 'x', tokens: 1, cost: 0.25 }, { botId: 'y', tokens: 6, cost: 0, partial: true },
      { botId: 'z', tokens: 3, cost: null }],
    rounds: [{ userSeq: 3, round: 1, tokens: 1, cost: 0.25 }, { userSeq: 12, round: 1, tokens: 3, cost: null },
      { userSeq: 12, round: 2, tokens: 6, cost: 0, partial: true }]
  }
  expect(first.rounds).toEqual([{ userSeq: 12, round: 2, tokens: 4, cost: null }])
  for (const meter of [usage, new GroupUsage(db)]) {
    expect(meter.cost('a')).toBe(0.25)
    expect(meter.summary('a', false)).toEqual({ tokens: 10, cost: 0.25, partial: true })
    expect(meter.summary('a')).toEqual(expected)
  }
})

it('pages one breakdown at a time and preserves prices and ordering on retry', () => {
  const usage = new GroupUsage(db)
  const rounds = { view: 'rounds', page: 0 } as const
  expect(usage.summary('a', rounds)).toMatchObject({ page: 0, pages: 0, entries: [] })
  for (let i = 1; i <= 9; ++i) usage.record('a', i, 1, 'b' + i, { tokens: i })
  const first = usage.summary('a', rounds)
  expect(first.entries.map(entry => entry.userSeq)).toEqual([9, 8, 7, 6, 5, 4, 3, 2])
  expect(first).not.toHaveProperty('members')
  expect(first).not.toHaveProperty('rounds')
  usage.record('a', 1, 1, 'b1', { tokens: 1, cost: 0 })
  expect(usage.summary('a', { ...rounds, page: 1 })).toEqual({ view: 'rounds', page: 1, pages: 2,
    tokens: 46, cost: 0, partial: true, entries: [{ userSeq: 1, round: 1, tokens: 2, cost: 0, partial: true }] })
  expect(usage.summary('a', { view: 'members', page: 1 })).toMatchObject({
    view: 'members', page: 1, pages: 2, entries: [{ botId: 'b9', tokens: 9, cost: null }] })
})

it('retains legacy amounts, isolates groups and clears cached details after a cascade', () => {
  db.exec(`CREATE TABLE group_usage(room TEXT REFERENCES rooms(id) ON DELETE CASCADE,
    userSeq INTEGER, round INTEGER, botId TEXT, tokens INTEGER NOT NULL, cost REAL NOT NULL,
    PRIMARY KEY(room,userSeq,round,botId)) WITHOUT ROWID;
    INSERT INTO group_usage VALUES('a',1,1,'x',2,0.125)`)
  const usage = new GroupUsage(db)
  expect(usage.summary('a', false)).toEqual({ tokens: 2, cost: 0.125 })
  usage.record('a', 1, 1, 'x', { tokens: 3 })
  usage.record('b', 1, 1, 'x', { tokens: 5, cost: 0 })
  expect(usage.summary('a').members).toEqual([{ botId: 'x', tokens: 5, cost: 0.125, partial: true }])
  usage.forget('a')
  expect(usage.summary('a').rounds).toEqual([{ userSeq: 1, round: 1, tokens: 5, cost: 0.125, partial: true }])
  db.exec("DELETE FROM rooms WHERE id='a'")
  expect(usage.summary('a')).toEqual({ tokens: 0, cost: 0, members: [], rounds: [] })
  expect(usage.cost('a')).toBe(0)
  expect(usage.summary('b', false)).toEqual({ tokens: 5, cost: 0 })
})
