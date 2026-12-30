import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { BotCollection } from '../../../../src/main/bots/collection'
import { BotRepository } from '../../../../src/main/bots/repository'
import { botStoragePaths } from '../../../../src/main/bots/storage-layout'
import type { PostgresRuntime } from '../../../../src/main/postgres/runtime'
import { botSettings, thoughtRange, type BotSettings } from '../../../../src/shared/bots'

it('defaults legacy thoughts and accepts fixed and full timer intervals', () => {
  expect(botSettings('cognition').thoughts).toMatchObject({ minMinutes: 10, maxMinutes: 90 })
  expect(thoughtRange({ minMinutes: 1, maxMinutes: 35_791 })).toEqual({ minMinutes: 1, maxMinutes: 35_791 })
  expect(thoughtRange({ minMinutes: 3, maxMinutes: 3 })).toEqual({ minMinutes: 3, maxMinutes: 3 })
  for (const [minMinutes, maxMinutes] of [[0, 3], [1.5, 5], [5, 4], [1, 35_792]]) {
    expect(() => thoughtRange({ minMinutes, maxMinutes })).toThrow('随机思考间隔')
  }
})

it('reads saved ranges from the directory without opening profiles, including legacy summaries', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-thought-range-'))
  try {
    const bots = new BotCollection(root, root)
    const paths = botStoragePaths(join(bots.root, 'bot'))
    await mkdir(paths.root, { recursive: true })
    const identity = { botId: 'bot', organizationId: 'org' }
    await writeFile(paths.summary, JSON.stringify({ ...identity, name: 'Bot', status: 'active', mode: 'cognition' }))
    const open = vi.spyOn(bots, 'get')
    await bots.list()
    expect((await bots.thoughtTiming('bot')).range).toEqual({ minMinutes: 10, maxMinutes: 90 })

    let settings: BotSettings = { ...botSettings('cognition'), thoughts: { randomness: 30, depth: 3, moodSwing: 25, initiative: 50 } }
    const db = { async query(sql: string, args: unknown[]) {
      if (sql.startsWith('UPDATE oneiron.bots')) settings = args[7] as BotSettings
      if (sql.startsWith('SELECT b.name')) return { rows: [{ name: 'Bot', status: 'active', settings: structuredClone(settings) }] }
      return { rows: sql.startsWith('SELECT settings') ? [{ mode: 'cognition' }] : [] }
    } }
    const pg = { use: (_: string, run: (client: typeof db) => unknown) => run(db) } as unknown as PostgresRuntime
    const repo = new BotRepository(paths, identity, pg)
    const bot = await repo.read()
    expect(bot.settings.thoughts).toMatchObject({ randomness: 30, minMinutes: 10, maxMinutes: 90 })
    const range = { minMinutes: 4, maxMinutes: 28 }
    bot.settings.thoughts = { ...bot.settings.thoughts!, ...range }
    await repo.save(bot)
    expect(settings.thoughts).toMatchObject(range)
    expect((await bots.list())[0]).not.toHaveProperty('thoughtRange')
    expect((await bots.thoughtTiming('bot')).range).toEqual(range)
    expect(open).not.toHaveBeenCalled()
  } finally { await rm(root, { recursive: true, force: true }) }
})
