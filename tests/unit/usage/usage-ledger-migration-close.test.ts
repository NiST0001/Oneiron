import { mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { afterEach, expect, it } from 'vitest'
import { UsageLedgerError, UsageLedgerStore, usageHash, zeroUsage } from '../../../src/main/usage-ledger-store'

const dirs: string[] = []
afterEach(async () => { await Promise.all(dirs.splice(0).map(dir => rm(dir, { recursive: true, force: true }))) })
async function fixture() {
  const dir = await mkdtemp(join(tmpdir(), 'oneiron-ledger-import-'))
  dirs.push(dir)
  const path = join(dir, 'ledger.json')
  const legacy = JSON.stringify({ data: { version: 1, revision: 4, collectedAt: 123, sessions: [
    { id: usageHash('session'), createdAt: 0, cwd: '/p', aliases: [], receipts: [receipt('first')] }
  ] } })
  await writeFile(path, legacy)
  return { dir, path, legacy, store: new UsageLedgerStore(path) }
}
function receipt(key: string) {
  return { entry: usageHash(key), digest: usageHash(key), at: 0, cwd: '/p', source: 'tool-summary' as const, usage: zeroUsage() }
}
const clean = async () => ({ value: undefined, dirty: false })

it('rolls back a failed first import and retries from the intact original', async () => {
  const { store, path, dir, legacy } = await fixture()
  const cause = new UsageLedgerError('collection-failed')
  await expect(store.transaction(clean, async () => { throw cause })).rejects.toBe(cause)
  expect(await readFile(path, 'utf8')).toBe(legacy)
  await expect(store.transaction(clean)).resolves.toMatchObject({ data: { revision: 4 } })
  await writeFile(path, 'obsolete')
  await expect(new UsageLedgerStore(path).transaction(clean)).resolves.toMatchObject({ data: { revision: 4 } })
  expect((await readdir(dir)).filter(name => name.includes('.tmp-'))).toEqual([])
})

it('holds the writer through verification, exposes only committed rows and releases on rejection', async () => {
  const { store, path } = await fixture()
  await store.transaction(clean)
  const other = new UsageLedgerStore(path)
  const cause = new Error('changed source')
  await expect(store.transaction(async data => {
    data.sessions[0].receipts.push(receipt('second'))
    return { dirty: true, value: undefined }
  }, async () => {
    await expect(other.transaction(clean)).rejects.toMatchObject({ code: 'ledger-locked' })
    expect((await other.readPublished()).sessions[0].receipts).toHaveLength(1)
    throw cause
  })).rejects.toMatchObject({ cause })
  expect((await other.transaction(clean)).data.revision).toBe(4)
  expect((await other.readPublished()).sessions[0].receipts).toHaveLength(1)
})

it('appends just the new receipt without updating or reinserting existing evidence', async () => {
  const { store, dir } = await fixture()
  await store.transaction(clean)
  const db = new DatabaseSync(join(dir, 'ledger.sqlite'))
  try {
    db.exec(`CREATE TABLE changes(kind TEXT);
      CREATE TRIGGER inserted AFTER INSERT ON receipts BEGIN INSERT INTO changes VALUES ('insert'); END;
      CREATE TRIGGER updated AFTER UPDATE ON receipts BEGIN INSERT INTO changes VALUES ('update'); END;
      CREATE TRIGGER removed AFTER DELETE ON receipts BEGIN INSERT INTO changes VALUES ('delete'); END;`)
    await store.transaction(async data => {
      data.sessions[0].receipts.push(receipt('second'))
      return { dirty: true, value: undefined }
    })
    expect(db.prepare('SELECT kind FROM changes').all()).toEqual([{ kind: 'insert' }])
    expect((await store.readPublished()).sessions[0].receipts).toEqual([receipt('first'), receipt('second')])
  } finally { db.close() }
})
