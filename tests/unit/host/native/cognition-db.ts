import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import type { Client } from 'pg'
import { it } from 'vitest'
import { botStoragePaths } from '../../../../src/main/bots/storage-layout'
import { PostgresRuntime } from '../../../../src/main/postgres/runtime'

export async function withCognition(run: (db: Client, root: string) => Promise<void>) {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-cognition-'))
  const pg = new PostgresRuntime(botStoragePaths(root))
  try {
    await pg.start('cognition')
    await pg.use('oneiron_cognition', db => run(db, root))
  } finally {
    await pg.shutdown()
    await rm(root, { recursive: true, force: true })
  }
}
export const dbTest = (name: string, run: Parameters<typeof withCognition>[0]) =>
  it.runIf(process.env.ONEIRON_BOT_RUNTIME_ROOT)(name, () => withCognition(run), 60000)
