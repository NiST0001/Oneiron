import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { build } from 'esbuild'
import { expect, it, onTestFinished, vi } from 'vitest'
import { WorkerUsageLedger } from '../../../../src/host/agent-service/usage-worker'
import { UsageLedgerStore } from '../../../../src/main/usage-ledger-store'

it('runs the bundled ledger in a thread, keeps bot discovery in the host and drains notifications before exit', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-usage-worker-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  const entry = join(root, 'agent-sidecar.mjs')
  const sessions = join(root, 'sessions'), bots = join(root, 'bots')
  const options = { ledgerPath: join(root, 'ledger.json'), sessionRoot: sessions }
  const botSessionRoots = vi.fn(async () => ({ paths: [bots], failed: false }))
  const ledger = new WorkerUsageLedger(pathToFileURL(entry).href, { ...options, botSessionRoots })
  const write = async (dir: string, id: string) => {
    const path = join(dir, `${id}.jsonl`), timestamp = '2026-06-01T00:00:00.000Z'
    await writeFile(path, [
      { type: 'session', version: 3, id, cwd: root, timestamp },
      { type: 'usage', id: 'sample', parentId: null, timestamp, provider: 'fixture', model: 'model', kind: 'cache_warm',
        usage: { input: 7, output: 1, cacheRead: 1, cacheWrite: 1, totalTokens: 10, cost: { input: 0.1, output: 0.1, cacheRead: 0, cacheWrite: 0, total: 0.2 } } }
    ].map(row => JSON.stringify(row)).join('\n') + '\n')
    return path
  }
  try {
    // Only the main thread imports agent-pipe. Leave it absent in this fixture.
    await build({ entryPoints: ['src/host/agent-sidecar.ts'], outfile: entry, bundle: true,
      external: ['./agent-pipe'], platform: 'node', format: 'esm', target: 'node22' })
    await mkdir(bots)
    await mkdir(join(sessions, 'bucket'), { recursive: true })
    await write(bots, 'bot')
    expect(await ledger.getSavedOverview()).toBeNull()
    await expect(ledger.captureSession('')).rejects.toMatchObject({ code: 'collection-failed' })
    expect(await ledger.getDisplayOverview()).toMatchObject({ totals: { total: 10 } })
    expect(await ledger.getLiveOverview({ date: '2026-06-01' })).toMatchObject({ records: 1 })
    expect(botSessionRoots).toHaveBeenCalledTimes(1)
    ledger.setBackgroundCollectionEnabled(true)
    ledger.scheduleSession(await write(join(sessions, 'bucket'), 'session'))
  } finally {
    ledger.stopBackgroundCollection()
    await ledger.shutdown()
  }
  const data = await new UsageLedgerStore(options.ledgerPath).readPublished()
  expect(data.sessions.map(session => session.receipts.length)).toEqual([1, 1])
})
