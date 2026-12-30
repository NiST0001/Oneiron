import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { manageTool } from '../../../../src/main/bots/channels/manage-tool'
import { blockSenderTool, channelChatTool, replyImageTool } from '../../../../src/main/bots/channels/tool'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { parseMessage } from '../../../../src/main/bots/channels/onebot11/messages'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { botSettings, type Bot } from '../../../../src/shared/bots'

it('routes native favorites and chat commands through the captured turn with resolved file paths', async () => {
  const call = vi.fn(async () => ({ emojiId: 'ok' }))
  const ctx = { cwd: tmpdir() } as any
  await manageTool(call).execute('m', { operation: 'upload_group_file', appId: '123', params: { group_id: 9 }, files: ['sample'] }, undefined, undefined, ctx)
  expect(call).toHaveBeenCalledWith({ action: 'channelManage', request: expect.objectContaining({
    appId: '123', operation: 'upload_group_file', params: { group_id: 9 }, files: [join(tmpdir(), 'sample')]
  }) }, undefined)
  await replyImageTool(call, () => 'qq').execute('a', { operation: 'stickerSave', id: 1 }, undefined, undefined, ctx)
  expect(call).toHaveBeenCalledWith({ action: 'replyImage', turnId: 'qq', request: expect.objectContaining({ operation: 'stickerSave', id: 1 }) }, undefined)
  await channelChatTool(call, () => 'qq').execute('b', { operation: 'send', file: 'sample', media: 'file' }, undefined, undefined, ctx)
  expect(call).toHaveBeenCalledWith({ action: 'channelChat', turnId: 'qq', request: expect.objectContaining({ file: join(tmpdir(), 'sample') }) }, undefined)
  await expect(channelChatTool(call, () => undefined).execute('c', { operation: 'read' }, undefined, undefined, ctx)).rejects.toThrow()
})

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
    await expect(service.channelChat('other', turnId, { operation: 'history' })).rejects.toThrow()
    expect(await service.channelChat('a', turnId, { operation: 'message' })).toBe('42')
    await service.replyImage('a', turnId, { file: '/tmp/cat.gif', text: '猫' })
    return { text: failText ? '补充' : '[[PASS]]' }
  }, { onebot11: () => ({ async run(e) { events = e; e.state('online') }, reply, send,
    async chat(message) { return { result: message.conversation } } }) })
  try {
    await service.update('a', { ...account, secret: '', endpoint: 'ws://localhost:3001' })
    await service.update('a', { ...account, preferences: { room: '42', settings: { mentionSeconds: 0 } } })
    if (kind === 'direct') {
      events.receive({ id: 'f', kind, text: '好友申请', conversation: '42', sender: '42', timestamp: 123,
        notice: { type: 'friend', flag: 'f' } })
      const request = { appId: account.appId, operation: 'notifications' }
      await expect(service.channelManage('other', request)).rejects.toThrow()
      await expect(service.channelManage('a', { ...request, appId: '999' })).rejects.toThrow()
      expect(await service.channelManage('a', request)).toMatchObject([{ flag: 'f' }])
      expect(turnId).toBe('')
    }
    events.receive({ id: '1', kind, text: '发图', conversation: '42', sender: kind === 'group' ? '99' : '42' })
    await vi.waitFor(async () => expect((await service.update('a'))[0]?.activity[0]).toMatchObject({
      state: failText ? 'failed' : 'sent', receipt: 1, hasAnswer: 1
    }))
    expect(send).toHaveBeenCalledExactlyOnceWith({ kind: kind === 'group' ? 'group' : 'user', id: '42' },
      { kind: 'image', file: '/tmp/cat.gif', text: '猫' }, expect.any(AbortSignal), expect.any(Function))
    expect(reply).toHaveBeenCalledTimes(failText ? 1 : 0)
    await expect(service.replyImage('a', turnId, { file: '/tmp/cat.gif' })).rejects.toThrow()
    await expect(service.channelChat('a', turnId, { operation: 'read' })).rejects.toThrow()
    const target = { appId: '123', kind: 'user' as const, id: '77' }
    await expect(service.channelChat('other', '', { operation: 'history', target })).rejects.toThrow()
    expect(await service.channelChat('a', '', { operation: 'history', target })).toBe('77')
    send.mockResolvedValueOnce('photo-2')
    await service.replyImage('a', '', { target, file: '/tmp/cat.gif' })
    expect(await service.replyImage('a', '', { target, operation: 'list' })).toMatchObject([{ messageId: 'photo-2' }])
    expect((await service.update('a'))[0]?.activity[0]).toMatchObject({ state: 'outbound' })
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})

it('carries recent reaction notices and real IDs into the next group context without triggering a reply', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-qq-reactions-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const key = { provider: 'onebot11', appId: '123' }
  let events!: ChannelEvents
  const reads: unknown[] = []
  const service = new BotChannels(root, {
    list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot
  }, async (_, turn) => {
    reads.push((await groupContext(turn, true)).room.reading)
    return { text: '[[PASS]]' }
  }, { onebot11: () => ({ async run(e) { events = e; e.state('online') }, reply: vi.fn() }) })
  try {
    await service.update('a', { ...key, secret: '' })
    await service.update('a', { ...key, preferences: { room: '9', settings: { mentionSeconds: 0 } } })
    events.receive(parseMessage({ post_type: 'notice', notice_type: 'group_msg_emoji_like', sub_type: 'add',
      group_id: 9, user_id: 42, message_id: 77, likes: [{ emoji_id: '66', count: 1 }] }, { ...key, botId: 'a', secret: '' })!)
    events.receive({ id: '78', kind: 'group', conversation: '9', sender: '42', text: '看这条', quoteId: '77' })
    await vi.waitFor(() => expect(reads).toMatchObject([{
      targets: [{ messageId: '78', quoteId: '77', trigger: true }],
      reactions: [{ messageId: '77', userId: '42', action: 'add', likes: [{ emojiId: '66' }] }]
    }]))
  } finally { await service.shutdown(); await rm(root, { recursive: true, force: true }) }
})

it('switches only the selected login, preserves manual state on credential failure and retries a missing login', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-isolated-login-'))
  const list = vi.fn(async () => ['a', 'b'].map(botId => ({ botId, name: botId, status: 'active' as const, mode: 'direct' as const })))
  const sessions = new Map<string, AbortSignal>()
  const read = vi.fn(async () => 'test')
  const service = new BotChannels(root, { list, open: vi.fn() }, vi.fn(), {
    onebot11: ({ appId }) => ({
      async run(e, signal) { sessions.set(appId, signal); e.state('online') }, reply: vi.fn()
    })
  }, { async store() { return 'ref' }, read, remove: vi.fn(async () => {}) })
  const toggle = (enabled: boolean) => service.connection('a', 'onebot11', '123', enabled, 'user')
  try {
    for (const [botId, appId] of [['a', '123'], ['b', '456']] as const) {
      await service.update(botId, { provider: 'onebot11', appId, secret: 'test', endpoint: 'ws://localhost:3001' })
    }
    const initial = sessions.get('123')!, other = sessions.get('456')!
    list.mockClear().mockRejectedValue(new Error('directory unavailable'))
    const rebind = () => service.update('a', { provider: 'onebot11', appId: '123', secret: 'test' })
    read.mockRejectedValueOnce(new Error('locked'))
    await expect(rebind()).rejects.toThrow('locked')
    expect(initial.aborted).toBe(false)
    expect((await rebind())[0]?.state).toBe('online')
    expect(initial.aborted).toBe(true)
    const replacement = sessions.get('123')!
    expect(replacement.aborted).toBe(false)
    await toggle(false)
    expect(replacement.aborted).toBe(true)
    await expect(service.outreach('a', { provider: 'onebot11', appId: '123', operation: 'friends' })).rejects.toThrow('请先连接')
    read.mockRejectedValueOnce(new Error('locked'))
    await expect(toggle(true)).rejects.toThrow('凭据')
    expect((await service.update('a'))[0]).toMatchObject({ state: 'disconnected', disconnectedBy: 'user' })
    await toggle(true)
    expect(sessions.get('123')!.aborted).toBe(false)
    expect(sessions.get('456')).toBe(other)
    expect(other.aborted).toBe(false)
    expect(list).not.toHaveBeenCalled()
    list.mockResolvedValue([{ botId: 'a', name: 'a', status: 'active', mode: 'direct' }])
    await service.stopBot('a')
    read.mockRejectedValueOnce(new Error('locked'))
    await service.start()
    expect((await service.update('a'))[0]?.state).toBe('credential')
    await toggle(true)
    expect((await service.update('a'))[0]?.state).toBe('online')
  } finally { await service.shutdown(); await rm(root, { recursive: true, force: true }) }
})

it('rechecks queued owner rights and cancels an active owner when the saved list changes', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-owner-revoke-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  let owners = '42', events!: ChannelEvents
  const first = Promise.withResolvers<void>()
  const open = vi.fn(async () => ({ ...bot, settings: { ...bot.settings, channelOwners: owners } }))
  const runs: boolean[] = [], results: string[] = []
  const service: BotChannels = new BotChannels(root, {
    list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open
  }, async (_, turn, signal) => {
    runs.push(!!turn.channelOwner)
    if (runs.length === 1) await first.promise
    else {
      if (runs.length === 3) {
        service.setAccess('a', true, '42,88')
        results.push(signal.aborted ? 'unexpected cancellation' : 'still owner')
        service.setAccess('a', true, '88')
        results.push(signal.aborted ? 'revoked' : 'still active')
      }
      await service.connection('a', 'onebot11', '123', false, 'agent', turn.id)
        .then(() => results.push('allowed'), () => results.push('denied'))
    }
    return { text: 'ok' }
  }, { onebot11: () => ({ async run(e) { events = e; e.state('online') }, reply: vi.fn() }) })
  const receive = (id: string, sender: string) => events.receive({ id, sender, conversation: sender, kind: 'direct', text: 'test' })
  try {
    await service.update('a', { provider: 'onebot11', appId: '123', secret: '', endpoint: 'ws://localhost:3001' })
    receive('1', '23')
    await vi.waitFor(() => expect(runs).toEqual([false]))
    receive('2', '42')
    await vi.waitFor(() => expect(open).toHaveBeenCalledTimes(2))
    owners = ''
    first.resolve()
    await vi.waitFor(() => expect(results).toEqual(['denied']))
    owners = '42'
    receive('3', '42')
    await vi.waitFor(() => expect(results).toEqual(['denied', 'still owner', 'revoked', 'denied']))
    expect(runs).toEqual([false, false, true])
    expect((await service.update('a'))[0]?.state).toBe('online')
  } finally { first.resolve(); await service.shutdown(); await rm(root, { recursive: true, force: true }) }
})

it('never credits a queued owner command for a concurrent manual disconnect', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-disconnect-race-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: { ...botSettings('direct'), channelOwners: '42' } } as Bot
  let events!: ChannelEvents
  const results: string[] = []
  const service: BotChannels = new BotChannels(root, {
    list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot
  }, async (_, turn) => {
    const manual = service.connection('a', 'onebot11', '123', false, 'user')
    void manual.then(() => results.push('manual'))
    await service.connection('a', 'onebot11', '123', false, 'agent', turn.id)
      .then(() => results.push('false success'), () => results.push('cancelled'))
    return { text: 'ok' }
  }, { onebot11: () => ({ async run(e) { events = e; e.state('online') }, reply: vi.fn() }) })
  try {
    await service.update('a', { provider: 'onebot11', appId: '123', secret: '', endpoint: 'ws://localhost:3001' })
    events.receive({ id: '1', sender: '42', conversation: '42', kind: 'direct', text: 'off' })
    await vi.waitFor(() => expect(results).toEqual(['cancelled', 'manual']))
    expect((await service.update('a'))[0]?.disconnectedBy).toBe('user')
  } finally { await service.shutdown(); await rm(root, { recursive: true, force: true }) }
})

it('keeps manual disconnects across restarts and lets an owner action disconnect its own login without waiting on itself', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-switch-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: { ...botSettings('direct'), channelOwners: '42' } } as Bot
  const events = new Map<string, ChannelEvents>(), stopped: string[] = [], receipts: string[] = []
  const remove = vi.fn(async () => {})
  const create = (): BotChannels => new BotChannels(root, {
    list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot
  }, async (_, turn) => {
    try {
      await service.connection('a', 'onebot11', '123', false, 'agent', turn.id)
      receipts.push('off')
    } catch { receipts.push('denied') }
    return { text: 'ok' }
  }, { onebot11: ({ appId }) => ({
    async run(e, signal) {
      events.set(appId, e)
      e.state('online')
      signal.addEventListener('abort', () => stopped.push(appId))
    },
    async reply() { return { messageId: 'r' } }
  }) }, { async store() { return 'ref' }, async read() { return 'test' }, remove })
  let service = create()
  const set = (enabled: boolean, actor: 'user' | 'agent') => service.connection('a', 'onebot11', '123', enabled, actor)
  const binding = { provider: 'onebot11', appId: '123', endpoint: 'ws://localhost:3001', secret: 'test' }
  try {
    await service.update('a', binding)
    await service.update('a', { ...binding, appId: '456' })
    const receive = (sender: string) => events.get('123')!.receive({ sender, id: sender, conversation: sender, kind: 'direct', text: 'off' })
    receive('23')
    await vi.waitFor(() => expect(receipts).toEqual(['denied']))
    receive('42')
    await vi.waitFor(() => expect(receipts).toEqual(['denied', 'off']))
    expect(stopped).toEqual(['123'])
    expect((await service.update('a'))[0]).toMatchObject({ state: 'disconnected', disconnectedBy: 'agent' })
    await set(true, 'agent')
    await set(false, 'agent')
    await set(false, 'user')
    expect(stopped).toEqual(['123', '123'])
    expect(remove).not.toHaveBeenCalled()
    await service.shutdown()
    events.clear()
    service = create()
    await service.start()
    expect([...events.keys()]).toEqual(['456'])
    await expect(set(true, 'agent')).rejects.toThrow('手动断开')
    await expect(set(false, 'agent')).rejects.toThrow('手动断开')
    await service.update('a', binding)
    expect(events.has('123')).toBe(false)
    await set(true, 'user')
    expect(events.has('123')).toBe(true)
    expect((await service.update('a'))[0]?.activity.length).toBeGreaterThan(0)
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
