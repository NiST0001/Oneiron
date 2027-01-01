import { appendFile, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'
import { join } from 'node:path'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createSessionUsageReader, readSessionUsageSnapshot } from '../../../src/main/agent/session-token-total'

const timestamp = '2026-01-01T00:00:00Z'
const header = { type: 'session', id: 'incremental', cwd: '/fixture', version: 3, timestamp }
const entry = (id: string, totalTokens: number, responseId = id, parentId: string | null = null) => ({
  type: 'message', id, parentId, timestamp,
  message: {
    role: 'assistant', provider: 'test', api: 'responses', model: 'fixture', responseId,
    timestamp: 1, content: [], stopReason: 'stop',
    usage: { input: totalTokens, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens,
      cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } }
  }
})
const lines = (...values: unknown[]) => values.map(value => JSON.stringify(value) + '\n').join('')
let dir: string
let path: string
beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), 'oneiron-usage-reader-'))
  path = join(dir, 'session.jsonl')
  await writeFile(path, lines(header, entry('a', 10)))
})
afterEach(async () => {
  vi.restoreAllMocks()
  await rm(dir, { recursive: true, force: true })
})

it('parses only appended lines while retaining parent, entry and event evidence across chunks', async () => {
  const read = createSessionUsageReader()
  await appendFile(path, lines({ type: 'custom', id: 'b', parentId: 'a', timestamp, customType: 'fixture', data: '长'.repeat(50000) }))
  const first = await read(path)
  first.receipts[0].usage.total = 99
  const tail = entry('d', 20, 'new', 'b')
  await appendFile(path, lines(entry('a', 10), entry('c', 10, 'a', 'b'), tail))
  const parse = vi.spyOn(JSON, 'parse')
  const next = await read(path, header)
  expect(parse).not.toHaveBeenCalledWith(JSON.stringify(header))
  expect(parse).toHaveBeenCalledWith(JSON.stringify(tail))
  parse.mockRestore()
  expect(next).toEqual(await readSessionUsageSnapshot(path))
  expect(next.total).toBe(30)
  expect(first.receipts).toHaveLength(1)
  await expect(read(path, { ...header, id: 'other' })).rejects.toThrow('Session usage unavailable')
})

it('resumes a committed SQLite checkpoint after restart and detects external prefix edits', async () => {
  const db = new DatabaseSync(':memory:')
  try {
    const first = entry('private-entry', 10, 'private-response')
    const custom = { type: 'custom', id: 'private-custom', parentId: first.id, timestamp, customType: 'fixture',
      data: 'private-content' + '长'.repeat(400000) }
    await writeFile(path, lines(header, first, custom))
    const restart = () => createSessionUsageReader()(path, header, { db })
    await restart()
    expect(db.prepare('SELECT body FROM usage_prefix_v1').get()?.body).not.toContain('private-')
    const tail = entry('tail', 5, 'other', custom.id)
    await appendFile(path, lines(tail, entry('copy', 10, 'private-response', 'tail')))
    const parse = vi.spyOn(JSON, 'parse')
    const next = await restart()
    expect(parse).not.toHaveBeenCalledWith(JSON.stringify(first))
    expect(parse).toHaveBeenCalledWith(JSON.stringify(tail))
    parse.mockRestore()
    expect(next).toEqual(await readSessionUsageSnapshot(path))
    expect(next.total).toBe(15)
    await appendFile(path, lines(entry('conflict', 20, 'private-response')))
    await expect(restart()).rejects.toThrow('Session usage unavailable')
    await writeFile(path, lines(header, entry(first.id, 11, 'private-response'), custom, tail,
      entry('copy', 11, 'private-response', 'tail'), entry('extra', 4)))
    expect(await restart()).toEqual(await readSessionUsageSnapshot(path))
    await writeFile(path, lines(header))
    expect(await restart()).toMatchObject({ total: 0, receipts: [] })
  } finally { db.close() }
})

it('rebuilds after a same-size prefix edit plus append and after truncation', async () => {
  const read = createSessionUsageReader()
  await read(path)
  await writeFile(path, lines(header, entry('a', 12), entry('b', 5)))
  expect(await read(path)).toEqual(await readSessionUsageSnapshot(path))
  await writeFile(path, lines(header))
  expect(await read(path)).toMatchObject({ total: 0, receipts: [] })
})

it('rejects a conflicting event across the boundary and discards partial tail state', async () => {
  const read = createSessionUsageReader()
  await read(path)
  await appendFile(path, lines(entry('b', 9), entry('c', 15, 'a')))
  await expect(read(path)).rejects.toThrow('Session usage unavailable')
  await writeFile(path, lines(header, entry('a', 10), entry('b', 11)))
  expect((await read(path)).total).toBe(21)
  await appendFile(path, JSON.stringify(entry('c', 1)))
  await expect(read(path)).rejects.toThrow('Session usage unavailable')
  await appendFile(path, '\n')
  expect((await read(path)).total).toBe(22)
})
