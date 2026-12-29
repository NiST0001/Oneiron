import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { memoryBatch, type ExtractMemory } from '../../../../src/main/bots/feedback/memory-batch'

const id = (room: string, seq: number) => `group:${room}:${seq}`
async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'channel-batch-'))
  const path = join(root, 'progress.json')
  const seen: string[][] = []
  const extract: ExtractMemory = async entries => { seen.push(entries.map(entry => entry.id)) }
  let shared = false
  const open = () => memoryBatch(path, true, () => shared)
  const batch = open()
  const add = (room: string, seq: number, scope?: string, extra?: Parameters<typeof batch>[8], review = extract) => {
    const key = id(room, seq)
    return batch('sid', [], 0, 3, review, [{ id: key, parentId: null, role: 'user', text: key }], 'auto',
      Array.from({ length: seq }, (_, i) => id(room, i + 1)), { channel: true, scope, ...extra })
  }
  return { seen, extract, open, batch, add, share: () => { shared = true },
    close: () => rm(root, { recursive: true, force: true }) }
}

it('keeps independent rooms and their cycles across main compact and restart', async () => {
  const f = await fixture()
  try {
    await f.add('a', 1, 'a')
    await f.add('b', 1, 'b')
    expect(await f.batch.hasGroups('sid')).toBe(false)
    await f.add('main', 1)
    await f.batch('sid', [], 0, 3, f.extract, undefined, 'manual')
    expect(f.seen).toEqual([[id('main', 1)]])
    expect(await f.open().hasGroups('sid')).toBe(false)
    await f.add('a', 2, 'a')
    await f.open()('sid', [], 0, 3, f.extract, [{ id: id('a', 3), parentId: null, role: 'user', text: '3' }],
      'auto', [1, 2, 3].map(n => id('a', n)), { channel: true, scope: 'a' })
    expect(f.seen).toEqual([[id('main', 1)], [id('a', 1), id('a', 2), id('a', 3)]])
  } finally { await f.close() }
})

it('joins outstanding room cycles once and lets shared compact see pending rooms', async () => {
  const f = await fixture()
  try {
    await f.add('a', 1, 'a')
    await f.add('a', 2, 'a')
    f.share()
    expect(await f.batch.hasGroups('sid')).toBe(true)
    await f.add('a', 3)
    await f.add('a', 4)
    expect(f.seen).toEqual([[id('a', 1), id('a', 2), id('a', 3)]])
    await f.open()('sid', [], 0, 3, f.extract, undefined, 'manual')
    expect(f.seen.at(-1)).toEqual([id('a', 4)])
  } finally { await f.close() }
})

it('moves pending turns with their count when a frozen shared delivery joins rooms', async () => {
  const f = await fixture()
  try {
    await f.add('a', 1, 'a')
    await f.add('a', 2, undefined, { shared: true })
    expect(await f.open().hasGroups('sid')).toBe(true)
    await f.add('a', 3, 'a')
    await f.add('a', 4)
    expect(f.seen).toEqual([[id('a', 1), id('a', 2), id('a', 4)]])
    f.share()
    await f.add('a', 5, undefined, { shared: false })
    await f.add('a', 6, undefined, { shared: false })
    expect(f.seen).toHaveLength(1)
    await f.add('a', 7)
    expect(f.seen[1]).toEqual([id('a', 3), id('a', 5), id('a', 6), id('a', 7)])
  } finally { await f.close() }
})

it('keeps continuation text without advancing the room cycle', async () => {
  const f = await fixture()
  try {
    await f.add('a', 1, 'a')
    await f.add('a', 2, 'a', { continuation: true })
    await f.add('a', 3, 'a')
    expect(f.seen).toEqual([])
    await f.add('a', 4, 'a')
    expect(f.seen).toEqual([[1, 2, 3, 4].map(n => id('a', n))])
  } finally { await f.close() }
})

it.each([true, false])('joins a reserved room review and retains failed work for restart (success=%s)', async success => {
  const f = await fixture()
  let release!: () => void, entered!: () => void
  const gate = new Promise<void>(resolve => { release = resolve })
  const started = new Promise<void>(resolve => { entered = resolve })
  try {
    await f.add('a', 1, 'a')
    await f.add('a', 2, 'a')
    const review = f.add('a', 3, 'a', {}, async () => {
      entered()
      await gate
      if (!success) throw Error('failed')
    })
    await started
    await f.add('a', 4, undefined, { shared: true })
    release()
    if (success) await review
    else await expect(review).rejects.toThrow('failed')
    const reopen = f.open()
    const keys = [1, 2, 3, 4].map(n => id('a', n))
    await reopen('sid', [], 0, 3, f.extract, undefined, 'auto', keys)
    expect(f.seen).toEqual(success ? [] : [keys])
    await reopen('sid', [], 0, 3, f.extract, undefined, 'manual')
    expect(f.seen).toEqual(success ? [[id('a', 4)]] : [keys])
  } finally { release(); await f.close() }
})

it('preserves a room registered while compact is in flight', async () => {
  const f = await fixture()
  let release!: () => void, entered!: () => void
  const gate = new Promise<void>(resolve => { release = resolve })
  const started = new Promise<void>(resolve => { entered = resolve })
  try {
    await f.add('main', 1)
    const compact = f.batch('sid', [], 0, 3, async () => { entered(); await gate }, undefined, 'manual')
    await started
    await f.add('a', 1, 'a')
    release()
    await compact
    await f.add('a', 2, 'a')
    await f.add('a', 3, 'a')
    expect(f.seen).toEqual([[id('a', 1), id('a', 2), id('a', 3)]])
  } finally { release(); await f.close() }
})
