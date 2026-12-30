import { readFile } from 'node:fs/promises'
import { afterEach, expect, it, vi } from 'vitest'
import { identifyAccount } from '../../../../src/main/bots/channels/identify'
import { OneBotAdapter } from '../../../../src/main/bots/channels/onebot'

const self = { platform: 'qq', user_id: '123' }
const other = { platform: 'qq', user_id: '456' }
const bots = [{ self: other, online: true }, { self, online: true }]
const frame = { id: 'event-1', time: 1712345678, type: 'message', detail_type: 'private', sub_type: '', self,
  message_id: 'm-8', user_id: '42', message: [{ type: 'text', data: { text: 'hello' } }], alt_message: 'hello' }

it('detects the online account when binding without a number', async () => {
  vi.stubGlobal('WebSocket', Socket)
  const probe = () => identifyAccount({ botId: 'a', provider: 'onebot12', appId: '', endpoint: 'ws://localhost:3001', secret: '' }, new AbortController().signal)
  const task = probe()
  const socket = Socket.instances.at(-1)!
  socket.connect()
  socket.update([bots[0]!])
  socket.ack(0, { bots })
  await expect(task).rejects.toThrow('多个在线账号')
  const single = probe()
  await Socket.instances.at(-1)!.login([{ self: other, online: false }, { self, online: true }])
  expect(await single).toBe('123')
  expect(Socket.instances.at(-1)!.readyState).toBe(3)
})

class Socket {
  static OPEN = 1
  static instances: Socket[] = []
  readyState = 1
  frames: { action: string; echo: string; params: object; self?: typeof self }[] = []
  onclose?: () => void
  onmessage?: (event: { data: string }) => void
  constructor(readonly url: string) { Socket.instances.push(this) }
  send(text: string) { this.frames.push(JSON.parse(text)) }
  emit(frame: object) { this.onmessage?.({ data: JSON.stringify(frame) }) }
  ack(index: number, data: unknown) { this.emit({ echo: this.frames[index].echo, status: 'ok', retcode: 0, data, message: '' }) }
  close() { this.readyState = 3; this.onclose?.() }
  connect(onebot_version = '12') {
    this.emit({ type: 'meta', detail_type: 'connect', version: { impl: 'test', version: '1', onebot_version } })
  }
  update(entries: typeof bots) {
    this.emit({ type: 'meta', detail_type: 'status_update', status: { good: true, bots: entries } })
  }
  async login(entries = bots) {
    this.connect()
    expect(this.frames[0]).toEqual({ action: 'get_status', params: {}, echo: expect.any(String) })
    this.ack(0, { good: true, bots: entries })
    await Promise.resolve()
  }
}

function start(secret = '') {
  vi.stubGlobal('WebSocket', Socket)
  const adapter = new OneBotAdapter({ botId: 'a', provider: 'onebot12', appId: '123', secret, endpoint: 'ws://localhost:3001/' })
  const events = { receive: vi.fn(), state: vi.fn() }
  const controller = new AbortController()
  const running = adapter.run(events, controller.signal)
  return { adapter, events, socket: Socket.instances[0], signal: controller.signal,
    stop: () => { controller.abort(); return running } }
}

afterEach(() => { Socket.instances.length = 0; vi.unstubAllGlobals() })

it('checks OneBot 12 identity and routes parallel actions by echo on a shared connection', async () => {
  const { adapter, events, socket, signal, stop } = start('one + two')
  try {
    expect(new URL(socket.url).searchParams.get('access_token')).toBe('one + two')
    expect(socket.frames).toHaveLength(0)
    await socket.login()
    expect(events.state).toHaveBeenCalledWith('online')
    socket.emit({ ...frame, self: other })
    socket.emit({ ...frame, self: { ...self, platform: 'telegram' } })
    socket.emit(frame)
    expect(events.receive).toHaveBeenCalledTimes(1)
    expect(events.receive).toHaveBeenCalledWith(expect.objectContaining({ id: 'm-8', conversation: '42', text: 'hello' }))
    const users = adapter.contacts('user', signal), groups = adapter.contacts('group', signal)
    expect(socket.frames[1]).toMatchObject({ action: 'get_friend_list', self })
    expect(socket.frames[2]).toMatchObject({ action: 'get_group_list', self })
    socket.ack(2, [{ group_id: '9', group_name: 'G' }])
    socket.ack(1, [{ user_id: '42', user_name: 'A', user_remark: 'B' }])
    expect(await groups).toEqual([{ id: '9', name: 'G' }])
    expect(await users).toEqual([{ id: '42', name: 'B' }])
    const text = 'reply'
    const reply = adapter.reply({ id: 'm-8', sender: '42', kind: 'group', conversation: '9', text: 'hello' }, text, signal)
    await vi.waitFor(() => expect(socket.frames[3]).toMatchObject({ action: 'send_message', self,
      params: { detail_type: 'group', group_id: '9', message: [
        { type: 'reply', data: { message_id: 'm-8' } }, { type: 'text', data: { text } }
      ] } }))
    socket.ack(3, { message_id: 'm-10' })
    await reply
    const sent = adapter.send({ kind: 'user', id: '42' }, { text: 'hi' }, signal)
    await vi.waitFor(() => expect(socket.frames[4]).toMatchObject({ action: 'send_message', self,
      params: { detail_type: 'private', user_id: '42' } }))
    socket.ack(4, { message_id: 'm-11' })
    expect(await sent).toBe('m-11')
  } finally { await stop() }
  expect(socket.readyState).toBe(3)
})

it('downloads an admitted file and uploads bytes before sending its new file ID', async () => {
  const { adapter, socket, signal, stop } = start()
  try {
    await socket.login()
    const transfer = adapter.withMedia([{ fileId: 'in', name: 'image.jpg', url: '', mime: 'image/jpeg' }], signal, async ([file]) => {
      expect(file).toMatch(/\.png$/)
      expect(await readFile(file, 'utf8')).toBe('abc')
      return adapter.send({ kind: 'user', id: '42' }, { file, kind: 'image' }, signal)
    })
    await vi.waitFor(() => expect(socket.frames[1]).toMatchObject({ action: 'get_file', self, params: { type: 'data', file_id: 'in' } }))
    socket.ack(1, { name: 'photo.png', data: 'YWJj' })
    await vi.waitFor(() => expect(socket.frames[2]).toMatchObject({ action: 'upload_file', self,
      params: { name: '1.png', type: 'data', data: 'YWJj' } }))
    socket.ack(2, { file_id: 'out' })
    await vi.waitFor(() => expect(socket.frames[3]).toMatchObject({ action: 'send_message', self,
      params: { message: [{ type: 'image', data: { file_id: 'out' } }] } }))
    socket.ack(3, { message_id: 'done' })
    expect(await transfer).toBe('done')
  } finally { await stop() }
})

it('uses pushed status before the snapshot and only disconnects for the bound account', async () => {
  const { socket, events, stop } = start()
  try {
    socket.connect()
    socket.emit(frame)
    expect(events.receive).not.toHaveBeenCalled()
    socket.update(bots)
    socket.ack(0, { good: true, bots: [{ self, online: false }] })
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('online'))
    socket.update([{ self: other, online: false }])
    socket.update([])
    socket.emit(frame)
    expect(events.receive).toHaveBeenCalledTimes(1)
    expect(events.state).toHaveBeenCalledTimes(1)
    socket.update([{ self, online: false }])
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('reconnecting', expect.any(String)))
  } finally { await stop() }
})

it('rejects a different account and keeps credentials out of public state', async () => {
  const { socket, events, stop } = start('private-token')
  try {
    await socket.login([{ self: other, online: true }, { self: { ...self, platform: 'telegram' }, online: true }])
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('authError', expect.any(String)))
    expect(events.state).not.toHaveBeenCalledWith('online')
    expect(JSON.stringify(events.state.mock.calls)).not.toContain('private-token')
  } finally { await stop() }
})

it('rejects a different protocol version before requesting status', async () => {
  const { socket, events, stop } = start()
  try {
    socket.connect('11')
    expect(socket.frames).toHaveLength(0)
    await vi.waitFor(() => expect(events.state).toHaveBeenCalledWith('authError', expect.any(String)))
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
    await vi.waitFor(() => expect(socket.frames[2]?.action).toBe('send_message'))
    socket.close()
    await expect(sending).rejects.toThrow('disconnected')
    await vi.waitFor(() => expect(Socket.instances).toHaveLength(2), { timeout: 3000 })
    const next = Socket.instances[1]
    await next.login()
    expect(next.frames).toHaveLength(1)
  } finally { await stop() }
})
