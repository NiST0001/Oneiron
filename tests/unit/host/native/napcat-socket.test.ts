import { afterEach, expect, it, vi } from 'vitest'
import { OneBotAdapter } from '../../../../src/main/bots/channels/onebot'

class Socket {
  static OPEN = 1
  static instances: Socket[] = []
  readyState = 1
  frames: { action: string; echo: string; params: object }[] = []
  onopen?: () => Promise<void>
  onclose?: () => void
  onmessage?: (event: { data: string }) => void
  constructor(readonly url: string) { Socket.instances.push(this) }
  send(text: string) { this.frames.push(JSON.parse(text)) }
  emit(frame: object) { this.onmessage?.({ data: JSON.stringify(frame) }) }
  ack(index: number, data: unknown) { this.emit({ echo: this.frames[index].echo, status: 'ok', retcode: 0, data }) }
  close() { this.readyState = 3; this.onclose?.() }
  async login(user_id = 123) {
    const opening = this.onopen!()
    expect(this.frames[0].action).toBe('get_login_info')
    this.ack(0, { user_id })
    await opening
  }
}

function start(secret = '') {
  vi.stubGlobal('WebSocket', Socket)
  const adapter = new OneBotAdapter({ botId: 'a', provider: 'napcat', appId: '123', secret, endpoint: 'ws://localhost:3001/' })
  const events = { receive: vi.fn(), state: vi.fn() }
  const controller = new AbortController()
  const running = adapter.run(events, controller.signal)
  return { adapter, events, socket: Socket.instances[0], signal: controller.signal,
    stop: () => { controller.abort(); return running } }
}

afterEach(() => { Socket.instances.length = 0; vi.unstubAllGlobals() })

it('checks login identity before handling messages and routes parallel actions by echo', async () => {
  const { adapter, events, socket, signal, stop } = start('one + two')
  try {
    expect(new URL(socket.url).searchParams.get('access_token')).toBe('one + two')
    const frame = { post_type: 'message', message_type: 'private', self_id: 123, message_id: -8, user_id: 42,
      sender: { user_id: 42, nickname: 'A' }, message: [{ type: 'text', data: { text: 'hello' } }] }
    socket.emit(frame)
    expect(events.receive).not.toHaveBeenCalled()
    await socket.login()
    expect(events.state).toHaveBeenCalledWith('online')
    socket.emit(frame)
    expect(events.receive).toHaveBeenCalledWith(expect.objectContaining({ conversation: '42', text: 'hello' }))
    const users = adapter.contacts('user', signal), groups = adapter.contacts('group', signal)
    socket.ack(2, [{ group_id: 9, group_name: 'G' }])
    socket.ack(1, [{ user_id: 42, nickname: 'A', remark: 'B' }])
    expect(await groups).toEqual([{ id: '9', name: 'G' }])
    expect(await users).toEqual([{ id: '42', name: 'B' }])
    const text = '[CQ:at,qq=all]'
    const reply = adapter.reply({ id: '-8', sender: '42', kind: 'group', conversation: '9', text: 'hello' }, text, signal)
    await vi.waitFor(() => expect(socket.frames[3]).toMatchObject({ action: 'send_group_msg', params: { group_id: 9,
      message: [{ type: 'reply', data: { id: '-8' } }, { type: 'text', data: { text } }] } }))
    socket.ack(3, { message_id: 10 })
    await reply
    const sent = adapter.send({ kind: 'user', id: '42' }, { face: 1 }, signal)
    await vi.waitFor(() => expect(socket.frames[4]).toMatchObject({ action: 'send_private_msg', params: { user_id: 42 } }))
    socket.ack(4, { message_id: -11 })
    expect(await sent).toBe('-11')
  } finally { await stop() }
  expect(socket.readyState).toBe(3)
})

it('rejects a different account and keeps credentials out of public state', async () => {
  const { socket, events, stop } = start('private-token')
  try {
    await socket.login(456)
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('authError', expect.any(String)))
    expect(events.state).not.toHaveBeenCalledWith('online')
    expect(JSON.stringify(events.state.mock.calls)).not.toContain('private-token')
  } finally { await stop() }
})

it('retires cancelled and disconnected actions without replaying them after reconnect', async () => {
  const { adapter, socket, signal, stop } = start()
  try {
    expect(new URL(socket.url).searchParams.has('access_token')).toBe(false)
    await socket.login()
    const cancel = new AbortController()
    const users = adapter.contacts('user', cancel.signal)
    cancel.abort()
    await expect(users).rejects.toMatchObject({ name: 'AbortError' })
    socket.ack(1, [])
    const sending = adapter.send({ kind: 'user', id: '42' }, { text: 'once' }, signal)
    await vi.waitFor(() => expect(socket.frames[2]?.action).toBe('send_private_msg'))
    socket.close()
    await expect(sending).rejects.toThrow('disconnected')
    await vi.waitFor(() => expect(Socket.instances).toHaveLength(2), { timeout: 3000 })
    const next = Socket.instances[1]
    await next.login()
    expect(next.frames).toHaveLength(1)
  } finally { await stop() }
})
