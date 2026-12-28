import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { blockSenderTool } from '../../../../src/main/bots/channels/tool'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { botSettings, type Bot } from '../../../../src/shared/bots'

it('uses the captured turn rather than a model-provided target', async () => {
  const call = vi.fn(async () => null)
  let turn: string | undefined
  const tool = blockSenderTool(call, () => turn)
  const execute = () => tool.execute('call', { sender: 'other', appId: 'other' }, undefined, undefined, {} as any)
  await expect(execute()).rejects.toThrow()
  expect(call).not.toHaveBeenCalled()
  turn = 'active'
  await execute()
  expect(call).toHaveBeenCalledExactlyOnceWith({ action: 'blockSender', turnId: 'active' })
})

it.each([['direct', false], ['group', false], ['group', true]] as const)(
  'sends images only to the active OneBot 11 %s, preserving receipts on text failure: %s', async (kind, failText) => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-image-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const account = { provider: 'onebot11', appId: '123' }
  const send = vi.fn(async () => 'photo-id'), reply = vi.fn(async () => { throw new Error('send failed') })
  let events!: ChannelEvents, turnId = ''
  const service: BotChannels = new BotChannels(root, {
    list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot
  }, async (_, turn) => {
    turnId = turn.id
    await service.replyImage('a', turnId, { file: '/tmp/cat.gif', text: '猫' })
    return { text: failText ? '补充' : '[[PASS]]' }
  }, { onebot11: () => ({ async run(e) { events = e; e.state('online') }, reply, send }) })
  try {
    await service.update('a', { ...account, secret: '', endpoint: 'ws://localhost:3001' })
    await service.update('a', { ...account, preferences: { room: '42', settings: { mentionSeconds: 0 } } })
    events.receive({ id: '1', kind, text: '发图', conversation: '42', sender: kind === 'group' ? '99' : '42' })
    await vi.waitFor(async () => expect((await service.update('a'))[0]?.activity[0]).toMatchObject({
      state: failText ? 'failed' : 'sent', receipt: 1, hasAnswer: 1
    }))
    expect(send).toHaveBeenCalledExactlyOnceWith({ kind: kind === 'group' ? 'group' : 'user', id: '42' },
      { kind: 'image', file: '/tmp/cat.gif', text: '猫' }, expect.any(AbortSignal), expect.any(Function))
    expect(reply).toHaveBeenCalledTimes(failText ? 1 : 0)
    await expect(service.replyImage('a', turnId, { file: '/tmp/cat.gif' })).rejects.toThrow()
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})

it('blocks only the current QQ sender on the active account and cancels their running and queued replies', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-channel-block-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const account = { provider: 'qq', appId: 'one' }
  const peer = { kind: 'user' as const, id: 'member' }
  const events = new Map<string, ChannelEvents>()
  const receive = (id: string, sender = peer.id, appId = account.appId) =>
    events.get(appId)!.receive({ id, text: id, kind: 'group', conversation: 'room', sender })
  const runs: string[] = [], replies: string[] = []
  let finished = '', cancelled = false
  const create = (): BotChannels => new BotChannels(root, {
    list: async () => [{ ...bot, avatar: bot.avatar ?? undefined, mode: 'direct' as const }], open: async () => bot
  }, async ({ botId }, turn, signal) => {
    const text = turn.messages.at(-1)!.text
    runs.push(text)
    if (text === 'check') {
      await expect(service.blockSender('wrong-bot', turn.id)).rejects.toThrow()
      finished = turn.id
    } else if (text === 'block') {
      await service.blockSender(botId, turn.id)
      cancelled = signal.aborted
    }
    return { text }
  }, { qq: ({ appId }) => ({
    async run(e) { events.set(appId, e); e.state('online') },
    async reply(message) { replies.push(`${appId}:${message.id}`) }
  }) }, { async store() { return 'ref' }, async read() { return 'test' }, async remove() {} })
  let service = create()
  try {
    for (const appId of ['one', 'two']) {
      await service.update('a', { ...account, appId, secret: 'test' })
      await service.update('a', { ...account, appId, preferences: { room: 'room', settings: { mentionSeconds: 0 } } })
    }
    receive('check')
    await vi.waitFor(() => expect(replies).toEqual(['one:check']))
    await expect(service.blockSender('a', finished)).rejects.toThrow()

    receive('block')
    receive('queued')
    receive('neighbor', 'other')
    receive('second', peer.id, 'two')
    await vi.waitFor(async () => {
      const rows = await service.update('a')
      const first = rows.find(row => row.appId === 'one')!
      expect(first.blocked).toEqual([peer])
      expect(first.activity.filter(row => row.sender === peer.id).map(row => row.state))
        .toEqual(['blocked', 'blocked', 'sent'])
      expect(rows.find(row => row.appId === 'two')!.blocked ?? []).toEqual([])
      expect(replies.slice().sort()).toEqual(['one:check', 'one:neighbor', 'two:second'])
    })
    expect(cancelled).toBe(true)
    expect(runs).not.toContain('queued')

    await service.shutdown()
    events.clear()
    service = create()
    await service.start()
    receive('still-blocked')
    const rows = await service.update('a')
    const restored = rows.find(row => row.appId === 'one')!
    expect(restored.blocked).toEqual([peer])
    expect(restored.activity).toHaveLength(4)
    await service.update('a', { ...account, block: { ...peer, enabled: false } })
    receive('restored')
    await vi.waitFor(() => expect(replies.at(-1)).toBe('one:restored'))
    expect(runs).not.toContain('still-blocked')
    expect(replies).toHaveLength(4)
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})
