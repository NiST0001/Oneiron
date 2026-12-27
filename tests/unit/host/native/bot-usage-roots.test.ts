import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { BotCollection } from '../../../../src/main/bots/collection'

it('isolates broken bot summaries for usage and distinguishes an offline registration from an unrelated folder', async () => {
  const profile = await mkdtemp(join(tmpdir(), 'oneiron-bot-usage-'))
  try {
    const bots = new BotCollection(profile, profile)
    const home = join(bots.root, 'healthy')
    const other = join(bots.root, 'other')
    const external = join(profile, 'external')
    await mkdir(home, { recursive: true })
    await mkdir(other)
    await writeFile(join(home, 'bot.json'), JSON.stringify({ botId: 'healthy', status: 'archived' }))
    const paths = [join(home, 'sessions')]
    expect(await bots.usageSessionRoots()).toEqual({ paths, failed: false })
    await writeFile(join(other, 'bot.json'), '{')
    await expect(bots.list()).rejects.toThrow(SyntaxError)
    expect(await bots.usageSessionRoots()).toEqual({ paths, failed: true })
    await rm(join(other, 'bot.json'))
    await writeFile(join(bots.root, 'remote.location.json'), JSON.stringify({ root: external }))
    expect(await bots.list()).toEqual([{ botId: 'healthy', status: 'archived' }])
    expect(await bots.usageSessionRoots()).toEqual({ paths, failed: true })
    await mkdir(external)
    await writeFile(join(external, 'bot.json'), JSON.stringify({ botId: 'remote' }))
    expect(await bots.usageSessionRoots()).toEqual({ paths: expect.arrayContaining([...paths, join(external, 'sessions')]), failed: false })
  } finally {
    await rm(profile, { recursive: true, force: true })
  }
})
