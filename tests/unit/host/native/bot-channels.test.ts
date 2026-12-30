import { mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { withQQMedia } from '../../../../src/main/bots/channels/qq-media'
import { sharedWindow } from '../../../../src/main/bots/perception/shared-window'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { replyLines, sendReplies } from '../../../../src/main/bots/channels/replies'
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
    payloads.length = 0
    const replies = replyLines('甲\n[[NEXT:0]]\n乙\n[[NEXT:0]]\n丙\n[[NEXT:0]]\n丁\n[[NEXT:1.5]]\n戊')
    const sequence = await sendReplies(adapter, direct, replies, controller.signal, () => true)
    expect(payloads.map(p => p.msg_seq)).toEqual([1, 2, 3, 4])
    expect(payloads.slice(0, 3).map(p => p.content)).toEqual(['甲', '乙', '丙'])
    expect(payloads[3]?.content).toContain('继续')
    expect(sequence?.sent).toBe('甲\n乙\n丙')
    expect(sequence?.parts?.[1]).toMatchObject({ id: 'sent-2', text: '乙' })
    expect(replyLines(sequence?.rest ?? '')).toEqual([{ text: '丁', pause: 0 }, { text: '戊', pause: 1500 }])
    const code = '~~~\n' + 'x'.repeat(11995) + '\n[[NEXT]]\n~~~'
    const split = await adapter.replyMany(direct, replyLines(code + '\n[[NEXT:1.5]]\n尾条'), controller.signal, () => true)
    expect(split.sent).toBe(code.slice(0, 12000))
    expect(split.restLines).toEqual([{ text: '[[NEXT]]\n~~~', pause: 0 }, { text: '尾条', pause: 1500 }])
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
    expect(settings.channelIndependentContext).toBe(false)
    const { toolMind } = await import('../../../../src/shared/bots')
    settings.mind = { ...toolMind, people: true, network: true }
    const bot = { botId: 'a', name: 'A', cwd: root, model, status: 'active', settings, tools: [], embedding: {} } as unknown as Bot
    const branch = [{ type: 'message', id: 'u', parentId: null, message: { role: 'user', content: '桌面私聊', timestamp: 1 } }]
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => branch, getSessionId: () => 'sid' } }
    const personId = 'channel:qq:1:direct:user'
    const message = (text: string, time: number, name = 'B') => ({ seq: time, botId: null, name, text, time, notice: 0 })
    const own = { ...message('当前用户上文', 3), personId }
    const topics = [
      { id: 'internal', name: '内部', messages: [message('内部群', 2)] },
      { id: 'qq', name: 'QQ', messages: [own] },
      { id: 'other', name: 'QQ', messages: [{ ...message('另一个 渠道账号', 4), personId: 'channel:qq:2:direct:user' }] }
    ]
    const prompts: import('../../../../src/main/agent/subagents').SubagentTask[] = []
    const calls: import('../../../../src/shared/bots').BotOperation[] = []
    const batches: import('../../../../src/shared/bots').BotTurnEntry[][] = []
    const fact = { id: 'fact', content: '喜欢红色', revision: 1 }
    const contact = { id: personId, name: 'B', impression: '细心' }
    const change = { operation: 'remember', content: '对方喜欢红色', weight: 60, confidence: 90 }
    let answer = 'ok'
    let cancelExtraction: (() => Promise<string>) | undefined
    const runtime = await createBotRuntime(async op => {
      calls.push(op)
      if (op.action === 'profile') return bot
      if (op.action === 'recentGroups') return topics
      if (op.action === 'people' && 'extraction' in op.source) await cancelExtraction?.()
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
      if (op.action === 'recall') return [fact]
      if (op.action === 'retain') { batches.push(op.entries); return { meter: [] } }
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ model, getActiveToolNames: () => [],
      extensionRunner: { createCommandContext: () => ctx } } as any), () => ({ getModel: () => model } as any), async task => {
      if (task.name === 'memory') batches.push(JSON.parse(task.task).turn)
      else prompts.push(task)
      const text = task.name === 'understanding' ? '{"memoryIds":["fact"]}'
        : task.name === 'decision' ? JSON.stringify({ goal: '继续', contacts: { people: [contact] } })
        : task.name === 'memory' ? JSON.stringify({ changes: [change], observations: [
          { entryId: JSON.parse(task.task).turn[0].id, contacts: { people: [contact] } }
        ] }) : answer
      return { name: task.name, status: 'completed', text }
    }, root, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
    const member = { botId: 'a', name: 'A', duty: '' }
    const turn = { phase: 'direct', externalChannel: true, channelProvider: 'qq', channelOwner: true, member,
      group: { id: 'qq', name: 'QQ', members: [member], host: 'a', mode: 'mention' } }
    const all = ['桌面私聊', '内部群', '当前用户上文', '另一个 渠道账号']
    const send = async (seq: number, text: string, sent = answer) => {
      prompts.length = calls.length = 0
      const request = { ...turn, id: `qq-${seq}`, messages: [own, { ...message(text, seq, `昵称${seq}`), personId }] }
      const result = JSON.parse(await runtime.group(JSON.stringify(request), false))
      expect(result.error).toBeUndefined()
      expect(result.warning ?? '').toBe('')
      if (result.text) {
        expect(result.channelMemory.input.role).toBe('user')
        expect(result.channelMemory.independent).toBe(!turn.channelOwner || settings.channelIndependentContext)
        // Save a different setting while the platform is delivering this independent turn.
        if (seq === 6) settings.channelIndependentContext = false
        const receipt = await runtime.group(JSON.stringify({ ...request,
          delivery: { memory: result.channelMemory, sent } }), false)
        if (seq === 6) {
          const progress = JSON.parse(await readFile(join(root, 'runtime', 'memory-batch.json'), 'utf8'))
          expect(progress.pending).toContainEqual(expect.objectContaining({ scope: 'qq',
            entries: expect.arrayContaining([expect.objectContaining({ id: 'group:qq:6' })]) }))
          settings.channelIndependentContext = true
        }
        expect(JSON.parse(receipt)).toMatchObject({ text: '' })
        if (cancelExtraction) expect(JSON.parse(receipt).error).toBeTruthy()
        else expect(JSON.parse(receipt).error).toBeUndefined()
      }
      expect(calls.filter(op => op.action === 'recall')).toMatchObject([{ query: text }])
      expect(prompts.map(task => task.name)).toEqual(mode === 'direct' ? ['group'] : ['understanding', 'decision', 'group'])
      expect(prompts.at(-1)?.botGroup).toMatchObject({ externalChannel: true, messaging: true })
      return result.text
    }
    turn.channelOwner = false
    expect(await send(4, '普通来信')).toBe('ok')
    for (const task of prompts) expect(task.task).not.toMatch(/桌面私聊|内部群|另一个 渠道账号/)
    turn.channelOwner = true
    for (const [index, independent] of [false, true, false].entries()) {
      settings.channelIndependentContext = independent
      expect(await send(5 + index, '接着说')).toBe('ok')
      for (const task of prompts) {
        const payload = JSON.parse(task.task)
        if (mode === 'cognition' && task.name !== 'understanding') {
          expect(task.task).not.toMatch(/接着说|当前用户上文|recentDialogue/)
          if (task.name === 'decision') expect(payload.memorySearchResults).toMatchObject([{ content: fact.content }])
          else expect(payload).not.toHaveProperty('memorySearchResults')
          continue
        }
        expect(payload.user).toBe('接着说')
        expect(payload.recentDialogue.at(-1)).toMatchObject({ id: personId, name: `昵称${5 + index}` })
        expect(payload.recentDialogue.find((m: { text: string }) => m.text === own.text)?.id).toBe(personId)
        expect(payload.recentDialogue.slice(0, -1).map((m: { text: string }) => m.text))
          .toEqual(independent ? ['当前用户上文'] : all)
        expect(mode === 'direct' ? payload.memories : payload.memorySearchResults).toMatchObject([{ content: fact.content }])
      }
      const people = calls.filter(op => op.action === 'people' && 'turn' in op.source)
      if (mode === 'cognition') expect(people).toMatchObject([{ update: { people: [{ id: personId }] } }])
      else expect(people).toEqual([])
    }

    settings.contextTurns = 1
    settings.memoryProfile.model = model
    for (const [index, independent] of [false, true].entries()) {
      settings.channelIndependentContext = independent
      batches.length = 0
      answer = independent ? '[[PASS]]' : 'ok'
      const input = independent ? '这条不用回复' : '记住红色'
      expect(await send(8 + index, input)).toBe(independent ? '' : 'ok')
      const entries = batches.flat().filter(entry => entry.text.includes(input))
      expect(entries).toMatchObject([{ role: 'user' }])
      const replies = batches.flat().filter(entry => entry.parentId === entries[0]!.id && entry.role === 'assistant')
      expect(replies.map(entry => entry.text)).toEqual(independent ? [] : ['ok'])
      expect(JSON.stringify(batches)).not.toContain('[[PASS]]')
      if (mode === 'cognition') {
        expect(calls).toContainEqual(expect.objectContaining({ action: 'commit', changes: [change] }))
        expect(calls).toContainEqual(expect.objectContaining({ action: 'people',
          source: expect.objectContaining({ extraction: expect.any(String), peers: [personId] }) }))
      }
    }
    answer = '这段草稿未送达'
    batches.length = 0
    await send(10, '只送达一段', '已送达片段')
    expect(batches.flat().filter(entry => entry.role === 'assistant').map(entry => entry.text)).toEqual(['已送达片段'])
    batches.length = 0
    await send(11, '平台发送失败', '')
    expect(batches.flat().map(entry => entry.role)).toEqual(['user'])
    if (mode === 'cognition') {
      cancelExtraction = () => runtime.group('qq-13', true)
      await send(13, '在人物回执期间中止')
      expect(calls.some(op => op.action === 'commit')).toBe(false)
      cancelExtraction = undefined
    }
    settings.autoMemory = settings.modelMemory = false
    settings.memoryProfile.model = null
    batches.length = 0
    answer = 'ok'
    expect(await send(14, '关闭自动提炼')).toBe('ok')
    expect(batches).toEqual([])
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

it('records silent direct and mentioned turns with usage, keeping failures and literal mentions distinct', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-silent-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  let events!: ChannelEvents
  const reply = vi.fn(async () => {})
  const service = new BotChannels(root, { list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot },
    async (_, turn) => {
      expect((await groupContext(turn)).system).toContain('[[PASS]]')
      const text = turn.messages.at(-1)!.text
      return text === 'failure' ? { error: 'failed', text: '' } : { text: text === 'empty' ? '  ' : text, usage: { tokens: 17 } }
    }, { qq: () => ({ async run(e) { events = e }, reply }) },
    { async store() { return 'abc' }, async read() { return 'test' }, async remove() {} })
  try {
    const key = { provider: 'qq', appId: 'one' }
    await service.update('a', { ...key, secret: 'test' })
    await service.update('a', { ...key, preferences: { room: group.conversation, settings: { mentionSeconds: 0 } } })
    events.receive({ ...direct, id: 'a', text: 'empty' })
    events.receive({ ...group, id: 'b', text: '[[PASS]]' })
    events.receive({ ...direct, id: 'c', text: 'failure' })
    events.receive({ ...direct, id: 'd', text: 'literal [[PASS]]' })
    await vi.waitFor(async () => {
      const [row] = await service.update('a')
      expect(row!.activity).toMatchObject([{ state: 'sent' }, { state: 'failed' },
        { state: 'ignored', tokens: 17 }, { state: 'ignored', tokens: 17 }])
    })
    expect(reply).toHaveBeenCalledOnce()
    expect(service.recentChannels(bot).flatMap(topic => topic.messages.map(m => m.text)))
      .toEqual(['empty', '[[PASS]]', 'literal [[PASS]]', 'literal [[PASS]]'])
  } finally {
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})

it('accounts for delivery-time memory once and forwards only confirmed text', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-delivery-memory-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  let events!: ChannelEvents
  const receipts: string[] = []
  const reply = vi.fn(async (m: { id: string }) => {
    if (m.id === 'bad') throw new Error('offline')
    return { sent: 'first part', rest: 'pending' }
  })
  const service = new BotChannels(root, { list: async () => [{ ...bot, avatar: undefined, mode: 'direct' as const }], open: async () => bot },
    async (_, turn) => {
      if (turn.delivery) {
        receipts.push(turn.delivery.sent)
        return { text: '', usage: { tokens: 3 } }
      }
      return { text: 'first part pending', usage: { tokens: 5, cost: 0.1 },
        channelMemory: { independent: false, input: { role: 'user', id: turn.id, parentId: null, text: 'hello' }, tasks: [] } }
    }, { qq: () => ({ async run(e) { events = e }, reply }) },
    { async store() { return 'abc' }, async read() { return 'test' }, async remove() {} })
  try {
    await service.update('a', { provider: 'qq', appId: 'one', secret: 'test' })
    events.receive({ ...direct, id: 'good' })
    events.receive({ ...direct, id: 'bad' })
    await vi.waitFor(async () => {
      const [row] = await service.update('a')
      expect(row!.activity).toMatchObject([{ state: 'failed', tokens: 8 }, { state: 'more', tokens: 8 }])
    })
    expect(receipts).toEqual(['first part', ''])
    expect(reply).toHaveBeenCalledTimes(2)
  } finally {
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
    await service.update('a', { ...key, preferences: { room: group.conversation, settings: { mentionSeconds: 0 } } })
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
    const account = { provider: 'qq', appId: '1' }
    await service.update('a', { ...account, preferences: { room: group.conversation, settings: { mentionSeconds: 0 } } })
    events.get('1')!.receive(direct)
    events.get('1')!.receive(group)
    events.get('2')!.receive(direct)
    events.get('1')!.receive({ ...direct, id: 'next', text: 'again' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(4), { timeout: 3000 })
    expect(windows.filter(w => w.length === 1)).toHaveLength(3)
    expect(windows).toContainEqual(['hello', 'ok', 'again'])
    const shared = service.recentChannels(bot)
    expect(shared.map(topic => topic.source)).toEqual(['QQ 私聊', 'QQ 群聊', 'QQ 私聊', 'QQ 私聊'])
    expect(sharedWindow([], 0, 0, bot.settings, shared, bot.botId).groups.map(m => m.text))
      .toEqual(['hello', 'ok', 'hello', 'ok', 'hello', 'ok', 'again', 'ok'])
    expect(service.recentChannels({ ...bot, botId: 'different' })).toEqual([])
    bot.settings.channelIndependentContext = true
    expect(service.recentChannels(bot)).toEqual([])
    bot.settings.channelIndependentContext = false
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
