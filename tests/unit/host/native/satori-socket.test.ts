import { afterEach, expect, it, vi } from 'vitest'
import { identifyAccount } from '../../../../src/main/bots/channels/identify'
import { SatoriAdapter } from '../../../../src/main/bots/channels/satori'

const login = { sn: 7, platform: 'ntqq', user: { id: '123' }, status: 1 }
const official = { ...login, sn: 8, platform: 'qq' }

it('detects the online account when binding without a number', async () => {
  vi.stubGlobal('WebSocket', Socket)
  const probe = () => identifyAccount({ botId: 'a', provider: 'satori', appId: '', endpoint: 'http://localhost:5600', secret: '' }, new AbortController().signal)
  const task = probe()
  const socket = Socket.instances.at(-1)!
  socket.onopen!()
  socket.emit(4, { logins: [official, login, { ...login, status: 0, user: { id: '456' } }] })
  expect(await task).toBe('123')
  const multi = probe()
  Socket.instances.at(-1)!.emit(4, { logins: [login, { ...login, user: { id: '456' } }] })
  await expect(multi).rejects.toThrow('多个在线账号')
  expect(Socket.instances.at(-1)!.readyState).toBe(3)
})

class Socket {
  static OPEN = 1
  static instances: Socket[] = []
  readyState = 1
  frames: object[] = []
  onopen?: () => void
  onclose?: (event: { code: number }) => void
  onmessage?: (event: { data: string }) => void
  constructor(readonly url: string) { Socket.instances.push(this) }
  send(text: string) { this.frames.push(JSON.parse(text)) }
  emit(op: number, body: object) { this.onmessage?.({ data: JSON.stringify({ op, body }) }) }
  close(code = 1000) { this.readyState = 3; this.onclose?.({ code }) }
}

function start(endpoint?: string) {
  vi.stubGlobal('WebSocket', Socket)
  const post = vi.fn<typeof fetch>()
  vi.stubGlobal('fetch', post)
  const adapter = new SatoriAdapter({ provider: 'satori', botId: 'a', appId: '123', secret: 'private-token', endpoint })
  const events = { state: vi.fn(), receive: vi.fn() }, controller = new AbortController()
  const running = adapter.run(events, controller.signal)
  const socket = Socket.instances.at(-1)!
  socket.onopen!()
  return { socket, adapter, events, post, signal: controller.signal, stop: () => { controller.abort(); return running } }
}

afterEach(() => { Socket.instances.length = 0; vi.unstubAllGlobals(); vi.useRealTimers() })

it('selects the NTQQ login and replies in the original channel using its full message id', async () => {
  const { socket, events, adapter, signal, post, stop } = start()
  try {
    expect(socket.url).toBe('ws://127.0.0.1:5600/v1/events')
    expect(socket.frames).toEqual([{ op: 3, body: { token: 'private-token' } }])
    const event = { type: 'message-created', login: { sn: 7, platform: 'ntqq', user: login.user }, user: { id: '42' },
      channel: { type: 1, id: 'private:uid42' }, message: { id: '1|42|9', content: 'hi' } }
    socket.emit(0, event)
    socket.emit(4, { logins: [official, login] })
    expect(events.state).toHaveBeenCalledWith('online')
    socket.emit(0, { ...event, login: official })
    socket.emit(0, { ...event, login: { ...login, sn: 6 } })
    socket.emit(0, event)
    expect(events.receive).toHaveBeenCalledTimes(1)
    post.mockResolvedValueOnce(Response.json([{ id: '1|42|10' }]))
    await adapter.reply(events.receive.mock.calls[0][0], 'ok', signal)
    expect(post).toHaveBeenCalledWith('http://127.0.0.1:5600/v1/message.create', expect.objectContaining({
      method: 'POST', headers: expect.objectContaining({ Authorization: 'Bearer private-token',
        'Satori-Platform': 'ntqq', 'Satori-User-ID': '123' })
    }))
    expect(JSON.parse(String(post.mock.calls[0][1]?.body))).toEqual({ channel_id: 'private:uid42', content: '<quote id="1|42|9"/>ok' })
  } finally { await stop() }
})

it('pages contacts and resolves a private channel before sending', async () => {
  const { socket, adapter, post, signal, stop } = start('https://example.org/satori/')
  try {
    expect(socket.url).toBe('wss://example.org/satori/v1/events')
    socket.emit(4, { logins: [login] })
    for (const data of [{ data: [{ user: { id: '42', name: 'A' }, nick: 'friend' }], next: 'cursor' },
      { data: [{ user: { id: '43', name: 'B' } }] }, { data: [{ id: '9', name: 'group' }] },
      { id: 'private:uid42' }, [{ id: '1|42|11' }]]) post.mockResolvedValueOnce(Response.json(data))
    expect(await adapter.contacts('user', signal)).toEqual([{ id: '42', name: 'friend' }, { id: '43', name: 'B' }])
    expect(await adapter.contacts('group', signal)).toEqual([{ id: '9', name: 'group' }])
    expect(await adapter.send({ kind: 'user', id: '42' }, { text: 'hi' }, signal)).toBe('1|42|11')
    expect(post.mock.calls.map(([url, init]) => [String(url).split('/').pop(), JSON.parse(String(init?.body))])).toEqual([
      ['friend.list', {}], ['friend.list', { next: 'cursor' }], ['guild.list', {}],
      ['user.channel.create', { user_id: '42' }], ['message.create', { channel_id: 'private:uid42', content: 'hi' }]
    ])
  } finally { await stop() }
})

it('reports an invalid token or a missing NTQQ account without exposing credentials', async () => {
  for (const invalidToken of [true, false]) {
    const { socket, events, stop } = start()
    try {
      if (invalidToken) socket.close(4004)
      else socket.emit(4, { logins: [official, { ...login, user: { id: '456' } }] })
      await Promise.resolve()
      expect(events.state).toHaveBeenCalledWith('authError', expect.any(String))
      expect(JSON.stringify(events.state.mock.calls)).not.toContain('private-token')
    } finally { await stop() }
  }
})

it('reconnects after a missing pong and cancels HTTP calls from the old login', async () => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
  const { socket, adapter, signal, post, stop } = start()
  try {
    socket.emit(4, { logins: [login] })
    vi.advanceTimersByTime(10000)
    expect(socket.frames[1]).toMatchObject({ op: 1 })
    socket.emit(2, {})
    vi.advanceTimersByTime(10000)
    post.mockImplementationOnce((_, init) => new Promise((_, reject) => {
      init!.signal!.addEventListener('abort', () => reject(init!.signal!.reason))
    }))
    const pending = adapter.contacts('group', signal)
    vi.advanceTimersByTime(10000)
    await expect(pending).rejects.toThrow('disconnected')
    vi.useRealTimers()
    await vi.waitFor(() => expect(Socket.instances).toHaveLength(2), { timeout: 3000 })
    const next = Socket.instances[1]
    next.onopen!()
    next.emit(4, { logins: [login] })
    expect(post).toHaveBeenCalledTimes(1)
  } finally { await stop() }
})
