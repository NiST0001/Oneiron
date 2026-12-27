import { mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { withQQMedia } from '../../../../src/main/bots/channels/qq-media'
import { sharedWindow } from '../../../../src/main/bots/shared-window'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { QQAdapter, qqParts, qqReply, qqText } from '../../../../src/main/bots/channels/qq'
import { botSettings, type Bot } from '../../../../src/shared/bots'

it('identifies with QQ, resumes the same session and delivers the reply through the REST API', async () => {
  const sockets: Socket[] = []
  class Socket {
    static OPEN = 1
    readyState = 1
    frames: unknown[] = []
    onmessage?: (event: { data: string }) => void
    onclose?: (event: { code: number }) => void
    constructor() { sockets.push(this) }
    send(text: string) { this.frames.push(JSON.parse(text)) }
    emit(frame: object) { this.onmessage?.({ data: JSON.stringify(frame) }) }
    close() { this.readyState = 3; this.onclose?.({ code: 1000 }) }
  }
  const http = vi.fn(async (url: string) => Response.json(url.endsWith('getAppAccessToken')
    ? { access_token: 'token', expires_in: '7200' } : url.endsWith('/gateway') ? { url: 'wss://test.invalid/' } : { id: 'sent' }))
  vi.stubGlobal('WebSocket', Socket)
  vi.stubGlobal('fetch', http)
  const controller = new AbortController()
  const adapter = new QQAdapter({ botId: 'a', appId: '1', provider: 'qq', secret: 'private' })
  const receive = vi.fn(), onGroup = vi.fn()
  const run = adapter.run({ state: vi.fn(), receive, group: onGroup }, controller.signal)
  try {
    await vi.waitFor(() => expect(sockets.length).toBe(1))
    const hello = { op: 10, d: { heartbeat_interval: 30000 } }
    sockets[0]!.emit(hello)
    expect(sockets[0]!.frames[0]).toMatchObject({ op: 2, d: { token: 'QQBot token', intents: 1 << 25 } })
    sockets[0]!.emit({ op: 0, t: 'READY', s: 1, d: { session_id: 'session' } })
    sockets[0]!.emit({ op: 7 })
    await vi.waitFor(() => expect(sockets.length).toBe(2), { timeout: 3000 })
    sockets[1]!.emit(hello)
    expect(sockets[1]!.frames[0]).toMatchObject({ op: 6, d: { seq: 1, session_id: 'session' } })
    sockets[1]!.emit({ op: 0, t: 'RESUMED', s: 2 })
    sockets[1]!.emit({ op: 0, t: 'GROUP_AT_MESSAGE_CREATE', s: 3, d: data })
    expect(receive).toHaveBeenCalledWith(group)
    sockets[1]!.emit({ op: 0, t: 'GROUP_BOT_RECV_SCOPE_CHANGE', s: 4, d: { group_openid: 'room', recv_msg_setting: 'all' } })
    expect(onGroup).toHaveBeenCalledWith('room', expect.objectContaining({ scope: 'all' }), false)
    sockets[1]!.emit({ op: 0, t: 'GROUP_MESSAGE_CREATE', s: 5, d: { ...data, id: 'all', mentions: [{ is_you: true }] } })
    expect(receive).toHaveBeenLastCalledWith({ ...group, id: 'all' })
    await adapter.reply(group, 'ok', controller.signal)
    expect(http).toHaveBeenLastCalledWith('https://api.bot.qq.com/v2/groups/room/messages', expect.objectContaining({
      method: 'POST', body: JSON.stringify(qqReply(group, 'ok').body)
    }))
  } finally {
    controller.abort()
    await run
    vi.unstubAllGlobals()
  }
})

it('shares QQ login refresh across cancellation and preserves outgoing quote indexes', async () => {
  const adapter = new QQAdapter({ botId: 'a', appId: '1', provider: 'qq', secret: 'private' })
  const cancelled = new AbortController(), live = new AbortController()
  const token = Promise.withResolvers<Response>()
  const http = vi.fn(async (url: string, options: RequestInit) => {
    if (url.endsWith('getAppAccessToken')) {
      options.signal?.addEventListener('abort', () => token.reject(options.signal?.reason))
      return token.promise
    }
    return Response.json({ id: 'sent', ext_info: { ref_idx: 'idx==' } })
  })
  vi.stubGlobal('fetch', http)
  try {
    const first = adapter.reply(group, 'cancel', cancelled.signal)
    const second = adapter.reply(group, 'ok', live.signal)
    cancelled.abort()
    token.resolve(Response.json({ access_token: 'token', expires_in: 7200 }))
    await expect(first).rejects.toThrow()
    await expect(second).resolves.toEqual({ sent: 'ok', rest: '', messageId: 'sent',
      parts: [{ id: 'sent', text: 'ok', refIdx: 'idx==' }] })
    await expect(adapter.send({ kind: 'group', id: 'room' }, { text: 'hi' }, live.signal))
      .resolves.toEqual({ id: 'sent', refIdx: 'idx==' })
    expect(http).toHaveBeenCalledTimes(3)
  } finally { vi.unstubAllGlobals() }
})

it('keeps the delivered prefix on QQ business errors and offers continuation at the reply limit', async () => {
  const adapter = new QQAdapter({ botId: 'a', appId: '1', provider: 'qq', secret: 'private' })
  const controller = new AbortController()
  const payloads: { content: string; msg_seq: number }[] = []
  let fail = true
  vi.stubGlobal('fetch', async (url: string, options: { body: string }) => {
    if (url.endsWith('getAppAccessToken')) return Response.json({ access_token: 'token', expires_in: 7200 })
    payloads.push(JSON.parse(options.body))
    return Response.json(fail && payloads.length === 2 ? { err_code: 40034005 } : { id: `sent-${payloads.length}` })
  })
  try {
    const text = 'a'.repeat(21000)
    await expect(adapter.reply(direct, text, controller.signal)).rejects.toMatchObject({
      sent: text.slice(0, 4000), message: expect.stringContaining('40034005')
    })
    expect(payloads.map(p => p.msg_seq)).toEqual([1, 2])
    payloads.length = 0
    await expect(adapter.reply(group, text, controller.signal)).rejects.toMatchObject({
      parts: [{ id: 'sent-1', text: text.slice(0, 4000) }]
    })
    fail = false
    payloads.length = 0
    const result = await adapter.reply(direct, text, controller.signal)
    expect(payloads.map(p => p.msg_seq)).toEqual([1, 2, 3, 4])
    expect(payloads.at(-1)?.content).toContain('继续')
    expect(result.sent + result.rest).toBe(text)
    payloads.length = 0
    const long = await adapter.reply(group, text, controller.signal)
    expect(long.parts).toEqual(payloads.map(p => ({ id: `sent-${p.msg_seq}`, text: p.content })))
    expect(long.parts?.[4]?.text).toContain('继续')
    expect(long.sent + long.rest).toBe(text)
  } finally { vi.unstubAllGlobals() }
})

it('splits QQ text on UTF-8 boundaries', () => {
  const text = '你🙂'.repeat(2000)
  const parts = qqParts(text)
  expect(parts.join('')).toBe(text)
  expect(parts.every(p => Buffer.byteLength(p) <= 4000)).toBe(true)
})

const data = { id: 'm', timestamp: new Date().toISOString(), content: ' hello ', group_openid: 'room', author: { member_openid: 'member', user_openid: 'user' } }
const direct = qqText('C2C_MESSAGE_CREATE', data)!
const group = qqText('GROUP_AT_MESSAGE_CREATE', data)!

it('replies to the original QQ user or group and skips unmentioned group messages', () => {
  expect(qqText('GROUP_MESSAGE_CREATE', data)).toBeUndefined()
  expect(qqText('C2C_MESSAGE_CREATE', { ...data, content: ' ' })).toBeUndefined()
  expect(direct.sender).toBe('user')
  expect(qqReply(direct, 'ok').path).toBe('/v2/users/user/messages')
  expect(group.sender).toBe('member')
  expect(qqReply(group, 'ok')).toEqual({ path: '/v2/groups/room/messages', body: { msg_type: 0, msg_id: 'm', msg_seq: 1, content: 'ok' } })
})

it.each(['direct', 'cognition'] as const)('switches the %s QQ prompt between shared and sender-only history', async mode => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-qq-window-'))
  try {
    await mkdir(join(root, 'runtime'))
    const model = { provider: 'fixture', id: 'test' }
    const settings = botSettings(mode)
    expect(settings.qqIndependentContext).toBe(false)
    const bot = { botId: 'a', name: 'A', cwd: root, model, status: 'active', settings, tools: [] } as unknown as Bot
    const branch = [{ type: 'message', id: 'u', parentId: null, message: { role: 'user', content: '桌面私聊', timestamp: 1 } }]
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => branch, getSessionId: () => 'sid' } }
    const message = (text: string, time: number) => ({ seq: time, botId: null, name: 'B', text, time, notice: 0 })
    const own = message('当前用户上文', 3)
    const topics = ['内部群', '当前用户上文', '另一个 QQ 账号'].map((text, i) =>
      ({ id: String(i), name: '测试', messages: [message(text, i + 2)] }))
    const prompts: string[][] = []
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'recentGroups') return topics
      if (op.action === 'workers') return {}
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ model, getActiveToolNames: () => [],
      extensionRunner: { createCommandContext: () => ctx } } as any), () => ({ getModel: () => model } as any), async task => {
      prompts.push(JSON.parse(task.task).recentDialogue.slice(0, -1).map((m: { text: string }) => m.text))
      return { name: task.name, status: 'completed', text: 'ok' }
    }, root, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
    const member = { botId: 'a', name: 'A', duty: '' }
    const turn = { id: 'qq-test', phase: 'direct', externalChannel: true, channelProvider: 'qq', member,
      group: { id: 'qq', name: 'QQ', members: [member], host: 'a', mode: 'mention' }, messages: [own, message('接着说', 5)] }
    for (const independent of [false, true, false]) {
      settings.qqIndependentContext = independent
      expect(JSON.parse(await runtime.group(JSON.stringify(turn), false)).text).toBe('ok')
    }
    const all = ['桌面私聊', '内部群', '当前用户上文', '另一个 QQ 账号']
    expect(prompts).toEqual([all, ['当前用户上文'], all])
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('passes an attachment-only event to the member exactly once without placing the URL in the prompt', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-qq-inbound-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const receive = qqText('C2C_MESSAGE_CREATE', { ...data, content: '', attachments: [
    { url: 'https://cdn.invalid/private', content_type: 'image/png' }
  ] })!
  const download = vi.fn(async () => new Response('fixture'))
  vi.stubGlobal('fetch', download)
  let events!: ChannelEvents
  let file = ''
  const reply = vi.fn(async () => {})
  const service = new BotChannels(root, { list: async () => [{ ...bot, avatar: bot.avatar ?? undefined, mode: 'direct' as const }], open: async () => bot }, async (_, turn) => {
    file = turn.mediaFiles![0]!
    const context = await groupContext(turn)
    expect(context.user.text).toBe('[图片]')
    expect(context.images).toEqual([{ type: 'image', mimeType: 'image/png', data: Buffer.from('fixture').toString('base64') }])
    expect(JSON.stringify(context)).not.toContain('cdn.invalid')
    return { text: 'ok' }
  }, { qq: () => ({ async run(e) { events = e }, withMedia: withQQMedia, reply }) },
  { async store() { return 'abc' }, async read() { return 'test' }, async remove() {} })
  try {
    await service.update('a', { provider: 'qq', appId: '1', secret: 'test' })
    events.receive(receive)
    events.receive(receive)
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    expect(download).toHaveBeenCalledOnce()
    await expect(readFile(file)).rejects.toMatchObject({ code: 'ENOENT' })
  } finally {
    vi.unstubAllGlobals()
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})

it('lets another chat send, preserves undelivered queued work and retries only on request', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-queues-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const key = { provider: 'qq', appId: 'one' }
  const ids: string[] = []
  let events!: ChannelEvents
  const create = () => new BotChannels(root, { list: async () => [{ ...bot, avatar: bot.avatar ?? undefined, mode: 'direct' as const }], open: async () => bot },
    async (_, turn, _signal, progress) => {
      progress?.({ stage: 'busy' })
      progress?.({ stage: 'starting' })
      return { text: turn.messages.at(-1)!.text }
    }, { qq: () => ({
      async run(e) { events = e; e.state('online') },
      async reply(message, _, signal) {
        ids.push(message.id)
        if (message.id === 'slow') await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve()))
      }
    }) }, { async store() { return 'abc' }, async read() { return 'test' }, async remove() {} })
  let service = create()
  try {
    await service.update('a', { ...key, secret: 'test' })
    events.receive({ ...direct, id: 'slow' })
    events.receive({ ...direct, id: 'queued' })
    events.receive({ ...group, id: 'another' })
    await vi.waitFor(() => expect(ids).toEqual(['slow', 'another']))
    await service.shutdown()
    service = create()
    await service.start()
    const row = (await service.update('a'))[0]!
    expect(row.pending).toHaveLength(1)
    expect(ids).toEqual(['slow', 'another'])
    const args = { ...key, seq: Number(row.pending[0]!.seq), directory: root }
    await service.history('a', 'channel.retry', args)
    await expect(service.history('a', 'channel.retry', args)).rejects.toThrow()
    await vi.waitFor(() => expect(ids).toEqual(['slow', 'another', 'queued']))
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})

it('isolates account and conversation windows, restores logins and never returns secrets', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-channels-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const events = new Map<string, ChannelEvents>()
  const windows: string[][] = []
  const reply = vi.fn(async () => {})
  const vault = new Map<string, string>()
  let serial = 0, badRead = false
  const notices: string[] = []
  const create = () => new BotChannels(root, { list: async () => [{ ...bot, avatar: bot.avatar ?? undefined, mode: 'direct' as const }], open: async () => bot },
    async (_, turn) => {
      expect(turn.externalChannel).toBe(true)
      windows.push(turn.messages.map(m => m.text))
      return { text: 'ok', usage: { tokens: 17, cost: 0.03 } }
    }, {
      qq: ({ appId }) => ({ reply, async run(e, signal) {
        events.set(appId, e)
        e.state('online')
        signal.addEventListener('abort', () => events.delete(appId))
      } })
    }, {
      async store(value) { const ref = String(++serial); vault.set(ref, value); return ref },
      async read(ref) { return badRead ? 'invalid' : vault.get(ref)! },
      async remove(ref) { vault.delete(ref) }
    }, id => notices.push(id))
  let service = create()
  try {
    const file = join(root, 'channels.json')
    await writeFile(file, JSON.stringify([{ botId: 'a', provider: 'qq', appId: '1', secret: 'legacy' }]))
    await service.start()
    expect(await readFile(file, 'utf8')).not.toContain('legacy')
    for (const appId of ['1', '2']) {
      const rows = await service.update('a', { provider: 'qq', appId, secret: 'private' })
      expect(JSON.stringify(rows)).not.toContain('private')
    }
    expect(await readFile(file, 'utf8')).not.toContain('private')
    const before = await readFile(file, 'utf8')
    badRead = true
    await expect(service.update('a', { provider: 'qq', appId: '1', secret: 'bad' })).rejects.toThrow()
    expect([...vault.values()]).toEqual(['private', 'private'])
    expect(await readFile(file, 'utf8')).toEqual(before)
    badRead = false
    // Make the atomic rename fail after the staged credential was verified.
    await rename(file, file + '.old')
    await mkdir(file)
    await expect(service.update('a', { provider: 'qq', appId: '1', secret: 'replacement' })).rejects.toThrow()
    expect([...vault.values()]).toEqual(['private', 'private'])
    await rm(file, { recursive: true })
    await rename(file + '.old', file)
    await service.shutdown()
    expect(events.size).toBe(0)
    service = create()
    await service.start()
    events.get('1')!.receive(direct)
    events.get('1')!.receive(group)
    events.get('2')!.receive(direct)
    events.get('1')!.receive({ ...direct, id: 'next', text: 'again' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(4), { timeout: 3000 })
    expect(windows.filter(w => w.length === 1)).toHaveLength(3)
    expect(windows).toContainEqual(['hello', 'ok', 'again'])
    const shared = service.recentQQ(bot)
    expect(shared.map(topic => topic.source)).toEqual(['QQ 私聊', 'QQ 群聊', 'QQ 私聊', 'QQ 私聊'])
    expect(sharedWindow([], 0, 0, bot.settings, shared, bot.botId).groups.map(m => m.text))
      .toEqual(['hello', 'ok', 'hello', 'ok', 'hello', 'ok', 'again', 'ok'])
    expect(service.recentQQ({ ...bot, botId: 'different' })).toEqual([])
    bot.settings.qqIndependentContext = true
    expect(service.recentQQ(bot)).toEqual([])
    bot.settings.qqIndependentContext = false
    const account = { provider: 'qq', appId: '1' }
    const user = { kind: 'user' as const, id: direct.sender, enabled: true }
    const room = { kind: 'group' as const, id: group.conversation, enabled: true }
    await service.update('a', { ...account, alias: { kind: 'user', id: direct.sender, name: '旅伴' } })
    const rows = await service.update('a', { ...account, block: user })
    expect(rows[0]?.aliases?.['user:user']).toBe('旅伴')
    expect(rows[0]?.recent).toContainEqual({ kind: 'user', id: direct.sender })
    await service.update('a', { ...account, block: room })
    await service.update('a', { ...account, secret: 'rotated' })
    await service.shutdown()
    service = create()
    await service.start()
    events.get('1')!.receive(direct)
    events.get('1')!.receive({ ...group, id: 'new-blocked' })
    events.get('2')!.receive(direct)
    events.get('2')!.receive({ ...direct, id: 'after', text: 'restart' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(5))
    expect(windows.at(-1)).toEqual(['hello', 'ok', 'restart'])
    await service.update('a', { ...account, block: { ...room, enabled: false } })
    events.get('1')!.receive({ ...group, id: 'other', sender: 'someone' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(6))
    expect(windows.at(-1)).toEqual(['hello', 'ok', 'hello'])
    expect(windows).toHaveLength(6)
    const detached = await service.update('a', account)
    expect(detached[0]?.state).toBe('detached')
    expect(detached[0]?.activity[0]).toMatchObject({ tokens: 17, cost: 0.03 })
    expect([...events.keys()]).toEqual(['2'])
    const args = { ...account, directory: root, seq: 0 }
    const { file: exported } = await service.history('a', 'channel.export', args)
    const output = await readFile(exported!, 'utf8')
    expect(output).not.toContain('rotated')
    expect(JSON.parse(output).messages).toHaveLength(4)
    const cleared = await service.history('a', 'channel.clear', args)
    expect(cleared.channels.map(row => row.appId)).toEqual(['2'])
    expect(notices).toContain('a')
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})
