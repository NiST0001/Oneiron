import { afterEach, expect, it, vi } from 'vitest'
import { MilkyAdapter } from '../../../../src/main/bots/channels/milky'
import { parseMessage } from '../../../../src/main/bots/channels/milky/messages'

const account = { botId: 'bot', provider: 'milky', appId: '123', secret: 'test+token', endpoint: 'https://bridge.invalid/milky/' }
const text = { type: 'text', data: { text: '你好' } }
const direct = { message_scene: 'friend', message_seq: 9, time: 1234, sender_id: 456, peer_id: 456,
  friend: { nickname: '小明', remark: '好友' }, segments: [text] }
const group = { message_scene: 'group', message_seq: 10, time: 1235, sender_id: 456, peer_id: 789,
  group_member: { nickname: '小明', card: '群名片' }, segments: [{ type: 'mention', data: { user_id: 123 } }, text] }

it('keeps private messages independent of group settings and excludes self and mismatched peers', () => {
  expect(parseMessage(direct, { ...account, groupMode: 'off' })).toMatchObject({ kind: 'direct', id: '9',
    sender: '456', conversation: '456', nickname: '好友', timestamp: 1234000, text: '你好' })
  expect(parseMessage({ ...direct, peer_id: 111 }, account)).toBeUndefined()
  expect(parseMessage({ ...group, sender_id: 123 }, account)).toBeUndefined()
})

it('uses concrete friend or group payloads only when the scene discriminator is absent', () => {
  expect(parseMessage({ ...direct, message_scene: undefined }, account)?.kind).toBe('direct')
  expect(parseMessage({ ...group, group: { group_id: 789 }, message_scene: undefined }, account)?.kind).toBe('group')
  expect(parseMessage({ ...direct, message_scene: 'temp' }, account)).toBeUndefined()
})

it('requires a targeted mention by default and applies room overrides to other group traffic', () => {
  const chatter = { ...group, segments: [{ type: 'mention_all', data: {} }, { type: 'mention', data: { user_id: 456 } }, text] }
  expect(parseMessage(chatter, account)).toBeUndefined()
  expect(parseMessage(chatter, { ...account, rooms: { '789': { mode: 'read' } } })).toMatchObject({ optionalReply: true })
  expect(parseMessage(group, { ...account, rooms: { '789': { mode: 'off' } } })).toBeUndefined()
  expect(parseMessage(group, { ...account, groupMode: 'auto' })?.optionalReply).toBeFalsy()
})

it('keeps market faces in order without changing group mention rules', () => {
  const face = { type: 'market_face', data: { summary: '[鼓掌]' } }
  const unnamed = { type: 'market_face', data: {} }
  expect(parseMessage({ ...direct, segments: [face] }, account)?.text).toBe('[鼓掌]')
  expect(parseMessage({ ...direct, segments: [unnamed] }, account)?.text).toBe('[表情]')
  expect(parseMessage({ ...group, segments: [face] }, account)).toBeUndefined()
  const targeted = parseMessage({ ...group, segments: [face, ...group.segments, unnamed] }, account)
  expect(targeted?.text).toBe('[鼓掌]你好[表情]')
  expect(targeted?.optionalReply).toBeFalsy()
})

it('preserves the quoted sequence and ordered temporary media URLs', () => {
  const message = parseMessage({ ...group, segments: [...group.segments, { type: 'reply', data: { message_seq: 8 } },
    { type: 'image', data: { temp_url: 'https://cdn.invalid/a.png' } },
    { type: 'record', data: { temp_url: 'https://cdn.invalid/voice' } },
    { type: 'video', data: { temp_url: 'https://cdn.invalid/v.mp4' } }] }, account)
  expect(message).toMatchObject({ quoteId: '8', text: '你好[引用消息 8][图片][语音][视频]', media: [
    { url: 'https://cdn.invalid/a.png', mime: 'image/png' }, { url: 'https://cdn.invalid/voice', mime: 'audio/silk' },
    { url: 'https://cdn.invalid/v.mp4', mime: 'video/mp4' }
  ] })
})

class Socket {
  static instances: Socket[] = []
  onopen?: () => void
  onclose?: () => void
  onmessage?: (event: { data: string }) => void
  constructor(readonly url: string) { Socket.instances.push(this) }
  emit(event_type: string, data: object, self_id = 123) {
    this.onmessage?.({ data: JSON.stringify({ self_id, event_type, data }) })
  }
  close() { this.onclose?.() }
}

function ok(data: object) { return Response.json({ status: 'ok', retcode: 0, data }) }
function start(login = ok({ uin: 123 })) {
  const post = vi.fn<typeof fetch>().mockResolvedValueOnce(login)
  vi.stubGlobal('fetch', post)
  vi.stubGlobal('WebSocket', Socket)
  const events = { state: vi.fn(), receive: vi.fn() }, controller = new AbortController()
  const adapter = new MilkyAdapter(account)
  const running = adapter.run(events, controller.signal)
  async function open() {
    await vi.waitFor(() => expect(Socket.instances).toHaveLength(1), { interval: 1 })
    const socket = Socket.instances[0]!
    socket.onopen!()
    return socket
  }
  return { adapter, events, post, open, signal: controller.signal, stop: () => { controller.abort(); return running } }
}

afterEach(() => { Socket.instances.length = 0; vi.unstubAllGlobals() })

it.each([401, 403, 200])('rejects HTTP %i with invalid credentials or a different login before subscribing', async status => {
  const { events, stop } = start(status === 200 ? ok({ uin: 321 }) : new Response(null, { status }))
  try {
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('authError', expect.any(String)), { interval: 1 })
    expect(Socket.instances).toHaveLength(0)
    expect(JSON.stringify(events.state.mock.calls)).not.toContain(account.secret)
  } finally { await stop() }
})

it('authenticates both transports, filters events by login and replies to the group sequence', async () => {
  const { open, post, events, adapter, signal, stop } = start()
  try {
    const socket = await open()
    expect(post).toHaveBeenCalledWith(account.endpoint + 'api/get_login_info', expect.objectContaining({
      method: 'POST', headers: expect.objectContaining({ Authorization: 'Bearer test+token' })
    }))
    expect(socket.url).toBe('wss://bridge.invalid/milky/event?access_token=test%2Btoken')
    expect(events.state).toHaveBeenCalledWith('online')
    socket.emit('message_receive', group, 321)
    socket.emit('message_recall', group)
    socket.emit('message_receive', group)
    expect(events.receive).toHaveBeenCalledTimes(1)
    const incoming = events.receive.mock.calls[0]![0]
    expect(incoming).toMatchObject({ kind: 'group', sender: '456', conversation: '789', nickname: '群名片', text: '你好' })
    post.mockResolvedValueOnce(ok({ message_seq: 11 }))
    expect(await adapter.reply(incoming, '收到', signal)).toEqual({ messageId: '11' })
    expect(post.mock.calls[1]![0]).toBe(account.endpoint + 'api/send_group_message')
    expect(JSON.parse(String(post.mock.calls[1]![1]?.body))).toEqual({ group_id: 789, message: [
      { type: 'reply', data: { message_seq: 10 } }, { type: 'text', data: { text: '收到' } }
    ] })
    post.mockResolvedValueOnce(ok({ message_seq: 12 })).mockResolvedValueOnce(ok({ message_seq: 13 }))
    await adapter.reply(incoming, '回前一位', signal, undefined, '9')
    await adapter.reply(incoming, '大家好', signal, undefined, '')
    expect(JSON.parse(String(post.mock.calls[2]![1]?.body)).message[0]).toEqual({ type: 'reply', data: { message_seq: 9 } })
    expect(JSON.parse(String(post.mock.calls[3]![1]?.body)).message).toEqual([{ type: 'text', data: { text: '大家好' } }])
  } finally { await stop() }
})

it('lists contacts and accepts private sends only with a delivery sequence', async () => {
  const { open, post, adapter, signal, stop } = start()
  try {
    await open()
    post.mockResolvedValueOnce(ok({ friends: [{ user_id: 456, ...direct.friend }] }))
      .mockResolvedValueOnce(ok({ groups: [{ group_id: 789, group_name: '群名', remark: '' }] }))
      .mockResolvedValueOnce(ok({ message_seq: 12 })).mockResolvedValueOnce(ok({}))
    expect(await adapter.contacts('user', signal)).toEqual([{ id: '456', name: '好友' }])
    expect(await adapter.contacts('group', signal)).toEqual([{ id: '789', name: '群名' }])
    const peer = { kind: 'user', id: '456' } as const
    expect(await adapter.send(peer, { text: '你好', face: 0 }, signal)).toBe('12')
    expect(post.mock.calls.slice(1).map(([url, init]) => [String(url).split('/').pop(), JSON.parse(String(init?.body))])).toEqual([
      ['get_friend_list', {}], ['get_group_list', {}],
      ['send_private_message', { user_id: 456, message: [text, { type: 'face', data: { face_id: '0' } }] }]
    ])
    await expect(adapter.send(peer, { text: 'hi' }, signal)).rejects.toThrow('message_seq')
  } finally { await stop() }
})

it('cancels in-flight HTTP and ignores late frames when the bot goes offline', async () => {
  const { open, post, adapter, events, signal, stop } = start()
  try {
    const socket = await open()
    post.mockImplementationOnce((_, init) => new Promise((_, reject) => {
      init!.signal!.addEventListener('abort', () => reject(init!.signal!.reason))
    }))
    const pending = adapter.contacts('group', signal)
    socket.emit('bot_offline', {})
    socket.emit('message_receive', direct)
    await expect(pending).rejects.toThrow('disconnected')
    expect(events.state).toHaveBeenCalledWith('reconnecting', expect.any(String))
    expect(events.receive).not.toHaveBeenCalled()
    expect(signal.aborted).toBe(false)
  } finally { await stop() }
})
