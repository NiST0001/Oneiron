import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { avatarTool } from '../../../../src/main/bots/action/avatar-tool'
import { BotCollection } from '../../../../src/main/bots/collection'
import { BotRepository } from '../../../../src/main/bots/repository'
import { botStoragePaths } from '../../../../src/main/bots/storage-layout'
import type { Bot } from '../../../../src/shared/bots'
import { makeStaticPng } from '../../../fixtures/static-png'

it('updates only the calling permanent member, preserving profile fields and the original on failure', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-avatar-'))
  try {
    const bots = new BotCollection(root, root)
    const paths = botStoragePaths(join(bots.root, 'editor'))
    await mkdir(paths.files, { recursive: true })
    const identity = { botId: 'a', organizationId: 'org' }
    const summary = { ...identity, name: '编辑', mode: 'direct', status: 'active', metadata: 'keep' }
    await writeFile(paths.summary, JSON.stringify(summary))
    const sessionPath = join(paths.sessions, 'a.jsonl')
    const repo = new BotRepository(paths, identity, {} as never)
    vi.spyOn(repo, 'open').mockResolvedValue({ ...identity, cwd: paths.files, sessionPath } as Bot)
    vi.spyOn(bots, 'get').mockResolvedValue(repo)
    await bots.open('a')
    const changed = vi.fn(), png = makeStaticPng()
    const encode = vi.fn(async () => png)
    bots.portrait = { changed, encode }
    expect(bots.channel('other')).toBeUndefined()
    const tool = avatarTool(bots.channel(sessionPath)!)
    const run = (input: Parameters<typeof tool.execute>[1]) => tool.execute('task', input, undefined, undefined, {} as any)
    expect(tool.name).toBe('oneiron_avatar')
    await writeFile(join(paths.files, '头像.png'), png)
    await run({ operation: 'set', path: '头像.png', x: 75, zoom: 200, botId: 'b' } as Parameters<typeof tool.execute>[1])
    expect(encode).toHaveBeenCalledWith(png, { path: '头像.png', x: 75, y: 50, zoom: 200 })
    const avatar = Buffer.from(png).toString('base64')
    expect(changed).toHaveBeenCalledWith('a', avatar)
    expect(await bots.list()).toMatchObject([{ botId: 'a', avatar }])
    encode.mockRejectedValueOnce(new Error('decode failed'))
    await expect(run({ operation: 'set', path: '头像.png' })).rejects.toThrow('decode failed')
    expect(await repo.avatar()).toBe(avatar)
    expect(changed).toHaveBeenCalledTimes(1)
    await run({ operation: 'remove' })
    expect(changed).toHaveBeenLastCalledWith('a', null)
    expect(JSON.parse(await readFile(paths.summary, 'utf8'))).toEqual(summary)
  } finally { await rm(root, { recursive: true, force: true }) }
})
