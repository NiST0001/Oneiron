import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { BotCollection } from '../../../../src/main/bots/collection'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { adapters } from '../../../../src/main/bots/channels/registry'
import { botSettings } from '../../../../src/shared/bots'
import type { BotRepository } from '../../../../src/main/bots/repository'

it('captures every direct session of an unopened external Bot and reports a failed capture without cancelling deletion', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-bot-delete-usage-'))
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
  try {
    const bots = new BotCollection(root, root)
    const home = join(root, 'external')
    const sessions = join(home, 'sessions')
    await mkdir(bots.root)
    await mkdir(join(sessions, 'bucket'), { recursive: true })
    await writeFile(join(bots.root, 'bot.location.json'), JSON.stringify({ root: home }))
    await writeFile(join(home, 'bot.json'), JSON.stringify({ botId: 'bot', organizationId: 'org' }))
    for (const name of ['old.jsonl', 'current.jsonl', 'notes.txt', 'bucket/nested.jsonl']) {
      await writeFile(join(sessions, name), name)
    }
    const captured: string[] = []
    const capture = async (path: string) => {
      captured.push(await readFile(path, 'utf8'))
      if (captured.length === 1) throw new Error('ledger locked')
    }
    const domain = createBotsDomain(bots, { filterModels: async models => models }, async () => [], async () => [],
      async () => [], undefined, undefined, undefined, undefined, undefined, undefined, capture)
    const result = await domain.execute('delete', { botId: 'bot' }, { target: null, ownerId: 1, intentRevision: 1, assertCurrent() {} })
    expect(result).toMatchObject({ items: [], warning: expect.stringContaining('用量采集失败') })
    expect(captured.sort()).toEqual(['current.jsonl', 'old.jsonl'])
    expect(existsSync(home)).toBe(false)
  } finally {
    warn.mockRestore()
    await rm(root, { recursive: true, force: true })
  }
})

it('drains only the deleted Bot’s channel before writer shutdown and restores its login and history on failure', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-bot-delete-channel-'))
  const bots = new BotCollection(root, root)
  const home = join(bots.root, 'bot'), sessions = join(home, 'sessions')
  const sessionPath = join(sessions, 'current.jsonl')
  const accounts = ['bot', 'other'].map(botId => ({ botId, provider: 'milky', appId: botId }))
  const logins = new Map<string, { events: ChannelEvents; signal: AbortSignal }>()
  const factory = vi.spyOn(adapters, 'milky').mockImplementation(({ botId }) => ({
    async run(events, signal) { logins.set(botId, { events, signal }); events.state('online') },
    async reply() {}
  }))
  const finish = Promise.withResolvers<void>()
  let domain: ReturnType<typeof createBotsDomain> | undefined
  try {
    for (const { botId } of accounts) {
      await mkdir(join(bots.root, botId, 'sessions'), { recursive: true })
      await writeFile(join(bots.root, botId, 'bot.json'), JSON.stringify({ botId, organizationId: 'org', status: 'active' }))
    }
    await writeFile(join(bots.root, 'channels.json'), JSON.stringify(accounts))
    vi.spyOn(bots, 'get').mockResolvedValue({ identity: { botId: 'bot' }, paths: { sessions },
      open: async () => ({ botId: 'bot', name: 'A', settings: botSettings('direct'), sessionPath, cwd: home }) } as unknown as BotRepository)
    const stop = vi.fn(async () => {}).mockRejectedValueOnce(new Error('writer busy'))
    const runner = vi.fn(async () => { await finish.promise; return { text: '', usage: { tokens: 12 } } })
    domain = createBotsDomain(bots, { filterModels: async models => models }, async () => [], async () => [],
      async () => [], undefined, undefined, stop, runner)
    const context = { target: null, ownerId: 1, intentRevision: 1, assertCurrent() {} }
    const args = { botId: 'bot' }
    await domain.execute('channel.list', args, context)
    const first = logins.get('bot')!, other = logins.get('other')!
    first.events.receive({ kind: 'direct', conversation: 'u', sender: 'u', id: 'm', text: 'hello' })
    await vi.waitFor(() => expect(runner).toHaveBeenCalledOnce())
    const removing = domain.execute('delete', args, context)
    await vi.waitFor(() => expect(first.signal.aborted).toBe(true))
    expect(stop).not.toHaveBeenCalled()
    finish.resolve()
    expect(await removing).toEqual({ error: 'writer busy' })
    expect(logins.get('bot')).not.toBe(first)
    expect(await domain.execute('channel.list', args, context)).toMatchObject({ channels: [{ state: 'online', activity: [{ tokens: 12 }] }] })
    expect(await domain.execute('delete', args, context)).toMatchObject({ items: [{ botId: 'other' }] })
    expect(await domain.execute('channel.list', args, context)).toEqual(expect.objectContaining({ channels: [] }))
    expect(logins.get('other')).toBe(other)
    expect(other.signal.aborted).toBe(false)
  } finally {
    finish.resolve()
    await domain?.shutdown?.()
    factory.mockRestore()
    await rm(root, { recursive: true, force: true })
  }
})

it('waits for the live writer before capturing its final session and removing the Bot', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-bot-delete-writer-'))
  try {
    const bots = new BotCollection(root, root)
    const home = join(bots.root, 'local')
    const sessions = join(home, 'sessions')
    const sessionPath = join(sessions, 'current.jsonl')
    await mkdir(sessions, { recursive: true })
    await writeFile(join(home, 'bot.json'), JSON.stringify({ botId: 'bot', organizationId: 'org' }))
    vi.spyOn(bots, 'get').mockResolvedValue({ identity: { botId: 'bot' }, paths: { sessions },
      open: async () => ({ sessionPath, cwd: home }) } as unknown as BotRepository)
    await bots.open('bot')
    const stop = vi.fn(async (path: string) => writeFile(path, 'last usage'))
    const captured: string[] = []
    await bots.remove('bot', stop, async path => { captured.push(await readFile(path, 'utf8')) })
    expect(stop).toHaveBeenCalledWith(sessionPath)
    expect(captured).toEqual(['last usage'])
    expect(existsSync(home)).toBe(false)
  } finally { await rm(root, { recursive: true, force: true }) }
})
