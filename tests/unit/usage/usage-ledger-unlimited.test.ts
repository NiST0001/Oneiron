import { DatabaseSync } from 'node:sqlite'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import * as fs from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { addUsage, UsageLedgerStore, usageHash, zeroUsage } from '../../../src/main/usage-ledger-store'
import type { LedgerDocument, LedgerSession } from '../../../src/main/usage-ledger-store'
import { createUsageLedgerDirectoryIo } from '../../fixtures/usage-ledger-directory-io'

vi.mock('node:fs/promises', async original => {
  const actual = await original<typeof import('node:fs/promises')>()
  return { ...actual, open: vi.fn(actual.open), lstat: vi.fn(actual.lstat), unlink: vi.fn(actual.unlink) }
})
const dirs: string[] = []
const directoryIo = createUsageLedgerDirectoryIo()
beforeEach(async () => {
  const actual = await vi.importActual<typeof import('node:fs/promises')>('node:fs/promises')
  vi.mocked(fs.open).mockReset().mockImplementation(directoryIo.open(actual))
  vi.mocked(fs.lstat).mockReset().mockImplementation(actual.lstat)
  vi.mocked(fs.unlink).mockReset().mockImplementation(actual.unlink)
})
afterEach(async () => {
  vi.restoreAllMocks()
  directoryIo.reset()
  await Promise.all(dirs.splice(0).map(dir => fs.rm(dir, { recursive: true, force: true })))
})
async function fixture() {
  const dir = await fs.mkdtemp(join(tmpdir(), 'oneiron-ledger-unlimited-'))
  dirs.push(dir)
  directoryIo.register(dir)
  const path = join(dir, 'ledger.json')
  return { dir, path, store: new UsageLedgerStore(path) }
}
const hash = (value: string) => usageHash(value)
function assertReleased(path: string) {
  const writer = new DatabaseSync(`${path}.lock`)
  try { writer.exec('BEGIN IMMEDIATE') } finally { writer.close() }
}
function session(index: number): LedgerSession {
  return { id: hash(`session-${index}`), cwd: '/fixture', createdAt: 0,
    aliases: [0, 1].map(alias => ({ path: hash(`path-${index}-${alias}`), receipt: hash('file'), stamp: hash('stamp') })), receipts: [] }
}

describe('usage ledger without artificial capacity limits', () => {
  it('persists and reloads more than 10k sessions, 20k aliases and 100k receipts without dropping evidence', async () => {
    const { path, store } = await fixture()
    await store.transaction(async data => {
      data.sessions = Array.from({ length: 10_001 }, (_, index) => session(index))
      data.sessions[0].receipts = Array.from({ length: 100_001 }, (_, index) => ({
        entry: hash(`entry-${index}`), digest: hash(`usage-${index}`), source: 'tool-summary' as const,
        cwd: '/fixture', at: index, usage: zeroUsage()
      }))
      return { value: undefined, dirty: true }
    })
    const reopened = await new UsageLedgerStore(path).transaction(async data => ({ value: {
      sessions: data.sessions.length, aliases: data.sessions.reduce((count, item) => count + item.aliases.length, 0),
      receipts: data.sessions[0].receipts.length, first: data.sessions[0].receipts[0].entry,
      last: data.sessions[0].receipts.at(-1)?.entry
    }, dirty: false }))
    expect(reopened.value).toEqual({ sessions: 10_001, aliases: 20_002, receipts: 100_001,
      first: hash('entry-0'), last: hash('entry-100000') })
    expect(reopened.data.revision).toBe(1)
    // Capacity removal does not permit conflicting evidence or overwrite the last good revision.
    await expect(new UsageLedgerStore(path).transaction(async data => {
      data.sessions[0].receipts.push(data.sessions[0].receipts[0])
      return { value: undefined, dirty: true }
    })).rejects.toMatchObject({ code: 'collection-failed' })
  }, 30_000)

  it('streams legacy envelopes over 64 MiB, ignores old checksums, and preserves extension fields', async () => {
    const { path, store } = await fixture()
    const data: LedgerDocument = Object.assign({ version: 1 as const, revision: 7, collectedAt: 0, sessions: [session(0)] }, { futureDocument: true })
    Object.assign(data.sessions[0], { futureSession: true })
    Object.assign(data.sessions[0].aliases[0], { futureAlias: true })
    data.sessions[0].receipts.push({ entry: hash('entry'), digest: hash('usage'), source: 'tool-summary', cwd: '/fixture', at: 0,
      usage: Object.assign(zeroUsage(), { futureUsage: 42 }), ...{ futureReceipt: true } })
    const envelope = { checksum: 'obsolete', futureEnvelope: { value: true }, data }
    const handle = await fs.open(path, 'w')
    try {
      const padding = Buffer.alloc(1024 * 1024, 32)
      for (let index = 0; index < 64; index++) await handle.writeFile(padding)
      await handle.writeFile(JSON.stringify(envelope) + '\n')
    } finally { await handle.close() }
    const loaded = await store.transaction(async value => ({ value: value.revision, dirty: false }))
    expect(loaded.value).toBe(7)
    expect(loaded.data).toEqual(data)
    await store.transaction(async () => ({ value: undefined, dirty: true }))
    expect(store.readPublishedFile()).toEqual({ ...envelope,
      data: { ...data, revision: 8, collectedAt: expect.any(Number) } })
  }, 30_000)

  it('checks only the lock carrier without scanning parent directories', async () => {
    const { dir, path, store } = await fixture()
    vi.mocked(fs.lstat).mockClear()
    await store.transaction(async () => ({ value: undefined, dirty: false }))
    const checked = vi.mocked(fs.lstat).mock.calls.map(([file]) => String(file))
    expect(checked.filter(file => file === dir)).toHaveLength(0)
    expect(checked).toEqual([`${path}.lock`])
  })

  it('reports genuine arithmetic overflow as invalid data rather than capacity', async () => {
    const total = zeroUsage()
    total.total = Number.MAX_SAFE_INTEGER
    expect(() => addUsage(total, { ...zeroUsage(), total: 1 })).toThrow(expect.objectContaining({ code: 'collection-failed' }))
    const { store } = await fixture()
    await expect(store.transaction(async data => {
      data.revision = Number.MAX_SAFE_INTEGER
      return { value: undefined, dirty: true }
    })).rejects.toMatchObject({ code: 'collection-failed' })
  })

  it('reuses an empty legacy marker and releases a live writer on process exit', async () => {
    const { path, store } = await fixture()
    const lock = `${path}.lock`
    await fs.writeFile(lock, '')
    const child = spawn(process.execPath, ['-e', `
      const writer = new (require('node:sqlite').DatabaseSync)(process.argv[1])
      writer.exec('BEGIN IMMEDIATE')
      process.stdout.write('held')
      process.stdin.resume()
    `, lock], { stdio: ['pipe', 'pipe', 'inherit'] })
    const exit = once(child, 'exit')
    const change = vi.fn(async () => ({ value: undefined, dirty: true }))
    try {
      await once(child.stdout, 'data')
      await expect(store.transaction(change)).rejects.toMatchObject({ code: 'ledger-locked' })
      expect(change).not.toHaveBeenCalled()
    } finally {
      child.kill('SIGKILL')
      await exit
    }
    await expect(store.transaction(change)).resolves.toMatchObject({ data: { revision: 1 } })
    expect(await fs.readFile(lock, 'utf8')).toBe('')
    expect(fs.unlink).not.toHaveBeenCalled()
    assertReleased(path)
  })
})
