import { readFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { afterEach, expect, it, vi } from 'vitest'
import { identifyAccount } from '../../../../src/main/bots/channels/identify'
import { OneBot11Adapter } from '../../../../src/main/bots/channels/onebot11'

it('detects the online account when binding without a number', async () => {
  vi.stubGlobal('WebSocket', Socket)
  const probe = () => identifyAccount({ botId: 'a', provider: 'onebot11', appId: '', endpoint: 'ws://localhost:3001', secret: '' }, new AbortController().signal)
  const task = probe()
  await Socket.instances.at(-1)!.login(456)
  expect(await task).toBe('456')
  expect(Socket.instances.at(-1)!.readyState).toBe(3)
})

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
    expect(this.frames[0]).toEqual({ action: 'get_login_info', params: {}, echo: expect.any(String) })
    this.ack(0, { user_id })
    await opening
  }
}

function start(secret = '') {
  vi.stubGlobal('WebSocket', Socket)
  const adapter = new OneBot11Adapter({ botId: 'a', provider: 'onebot11', appId: '123', secret, endpoint: 'ws://localhost:3001/' })
  const events = { receive: vi.fn(), state: vi.fn() }
  const controller = new AbortController()
  const running = adapter.run(events, controller.signal)
  return { adapter, events, socket: Socket.instances[0], signal: controller.signal,
    stop: () => { controller.abort(); return running } }
}

afterEach(() => { Socket.instances.length = 0; vi.unstubAllGlobals() })

it('receives join notices and routes management through the logged-in socket', async () => {
  const { adapter, events, socket, signal, stop } = start()
  try {
    await socket.login()
    socket.emit({ post_type: 'notice', notice_type: 'group_increase', self_id: 123, user_id: 42, group_id: 9 })
    expect(events.receive).toHaveBeenCalledWith(expect.objectContaining({ notice: expect.objectContaining({ type: 'group_increase' }) }))
    const task = adapter.manage({ appId: '123', operation: 'set_group_ban', params: { group_id: 9, user_id: 42, duration: 0 } }, signal)
    expect(socket.frames[1]).toMatchObject({ action: 'set_group_ban', params: { group_id: 9, user_id: 42, duration: 0 } })
    socket.ack(1, null)
    await expect(task).resolves.toMatchObject({ ok: true })
    const partial = adapter.manage({ appId: '123', operation: 'set_group_kick_members', params: { group_id: 9, user_id: [1, 2] } }, signal)
    socket.emit({ echo: socket.frames[2].echo, status: 'failed', retcode: 1200, wording: 'NERONET_KICK_INCOMPLETE: detail' })
    await expect(partial).rejects.toThrow(/^OneBot 11 API 1200 NERONET_KICK_INCOMPLETE$/)
    expect(socket.frames).toHaveLength(3)
  } finally { await stop() }
})

it('checks OneBot 11 login, routes contacts by echo and returns the quoted reply ID', async () => {
  const { adapter, events, socket, signal, stop } = start('one + two')
  try {
    expect(new URL(socket.url).searchParams.get('access_token')).toBe('one + two')
    const frame = { post_type: 'message', message_type: 'private', self_id: 123, message_id: -8, user_id: 42,
      sender: { user_id: 42, nickname: 'A' }, message: [{ type: 'text', data: { text: 'hello' } }] }
    socket.emit(frame)
    expect(events.receive).not.toHaveBeenCalled()
    await socket.login()
    expect(events.state).toHaveBeenCalledWith('online')
    socket.emit({ ...frame, self_id: 456 })
    socket.emit(frame)
    expect(events.receive).toHaveBeenCalledTimes(1)
    expect(events.receive).toHaveBeenCalledWith(expect.objectContaining({ conversation: '42', text: 'hello' }))
    const users = adapter.contacts('user', signal), groups = adapter.contacts('group', signal)
    expect(socket.frames.map(frame => frame.action)).toEqual(['get_login_info', 'get_friend_list', 'get_group_list'])
    socket.ack(2, [{ group_id: 9, group_name: 'G' }])
    socket.ack(1, [{ user_id: 42, nickname: 'A', remark: 'B' }])
    expect(await groups).toEqual([{ id: '9', name: 'G' }])
    expect(await users).toEqual([{ id: '42', name: 'B' }])
    const text = '[CQ:at,qq=all]'
    const reply = adapter.reply({ id: '-8', sender: '42', kind: 'group', conversation: '9', text: 'hello' }, text, signal)
    await vi.waitFor(() => expect(socket.frames[3]).toEqual({ action: 'send_group_msg', echo: expect.any(String), params: { group_id: 9,
      message: [{ type: 'reply', data: { id: '-8' } }, { type: 'text', data: { text } }] } }))
    socket.ack(3, { message_id: 10 })
    expect(await reply).toEqual({ messageId: '10' })
  } finally { await stop() }
  expect(socket.readyState).toBe(3)
})

it('resolves opaque images, expired CQ links and market GIFs in message order, then removes the files', async () => {
  const { adapter, events, socket, signal, stop } = start()
  try {
    await socket.login()
    const fetch = vi.fn(async (url: string) => url.endsWith('/expired')
      ? new Response('expired', { status: 403 }) : new Response(Buffer.from('GIF89a'), { headers: { 'content-type': 'image/gif' } }))
    vi.stubGlobal('fetch', fetch)
    socket.emit({ post_type: 'message', message_type: 'private', user_id: 42, message_id: 1,
      message: '[CQ:image,file=opaque][CQ:image,file=old.jpg,url=https://cdn.invalid/expired][CQ:mface,emoji_id=0123456789abcdef0123456789abcdef]' })
    const media = events.receive.mock.calls[0]![0].media
    const files = adapter.withMedia(media, signal, async paths => {
      expect(paths.map(path => path.split('.').pop())).toEqual(['png', 'gif', 'gif'])
      expect(await readFile(paths[0]!)).toEqual(Buffer.from('89504e47', 'hex'))
      return paths
    })
    await vi.waitFor(() => expect(socket.frames[1]).toMatchObject({ action: 'get_image', params: { file: 'opaque' } }))
    socket.ack(1, { file: 'base64://iVBORw==', url: '' })
    await vi.waitFor(() => expect(socket.frames[2]).toMatchObject({ action: 'get_image', params: { file: 'old.jpg' } }))
    socket.ack(2, { url: 'https://cdn.invalid/fresh', content_error: 'size' })
    await expect(readFile((await files)[0]!)).rejects.toMatchObject({ code: 'ENOENT' })
    expect(fetch.mock.calls[2]?.[0]).toContain('/raw200.gif')
  } finally { await stop() }
})

it('retains the original source positions when an embedded image has expired', async () => {
  const { adapter, signal, socket, stop } = start()
  try {
    await socket.login()
    vi.stubGlobal('fetch', vi.fn(async (url: string) => url.endsWith('old')
      ? new Response(null, { status: 404 }) : new Response(Buffer.from('GIF89a'))))
    const media = ['old', 'new'].map(name => ({ author: '42', name, mime: 'image/gif', url: 'https://cdn.invalid/' + name }))
    await adapter.withMedia(media, signal, async (files, positions) => {
      expect(files).toHaveLength(1)
      expect(positions).toEqual([1])
    })
  } finally { await stop() }
})

it('adds and manages native account favorites, sends to the selected chat and accepts null acknowledgements', async () => {
  const { adapter, signal, socket, stop } = start()
  try {
    await socket.login()
    const saved = adapter.favorite({ operation: 'stickerSave', bytes: Buffer.from('GIF') }, signal)
    expect(socket.frames[1]).toMatchObject({ action: 'add_custom_face', params: { file: 'base64://R0lG' } })
    socket.ack(1, { emoji_id: 'abc' })
    expect(await saved).toEqual({ savedTo: 'account', emojiId: 'abc' })
    const list = adapter.favorite({ operation: 'stickerList' }, signal)
    const details = adapter.favorite({ operation: 'stickerDetails' }, signal)
    expect(socket.frames[2]).toMatchObject({ action: 'fetch_custom_face', params: { return_type: 'id' } })
    expect(socket.frames[3]?.action).toBe('fetch_custom_face_detail')
    socket.ack(2, ['abc'])
    socket.ack(3, [{ emoji_id: 'abc', desc: '猫', url: 'private' }])
    expect(await list).toEqual({ emojiIds: ['abc'] })
    expect(await details).toEqual({ stickers: [{ emojiId: 'abc', description: '猫' }] })
    const sent = adapter.send({ kind: 'group', id: '9' }, { emojiId: 'abc' }, signal)
    await vi.waitFor(() => expect(socket.frames[4]).toMatchObject({ action: 'send_custom_face', params: { group_id: 9, emoji_id: 'abc' } }))
    socket.ack(4, { message_id: 34 })
    expect(await sent).toBe('34')
    for (const [operation, action] of [['stickerPin', 'move_custom_face_to_front'], ['stickerRename', 'modify_custom_face'], ['stickerDelete', 'delete_custom_face']] as const) {
      const result = adapter.favorite({ operation, emojiId: 'abc', description: '猫' }, signal)
      expect(socket.frames.at(-1)).toMatchObject({ action, params: { emoji_id: 'abc' } })
      socket.ack(socket.frames.length - 1, null)
      expect(await result).toMatchObject({ ok: true })
    }
  } finally { await stop() }
})

it('sends inline media to a friend only while the request is active', async () => {
  const { adapter, socket, signal, stop } = start()
  try {
    await socket.login()
    const file = fileURLToPath(import.meta.url)
    const peer = { kind: 'user', id: '42' } as const
    await expect(adapter.send(peer, { file }, signal, () => false)).rejects.toThrow('cancelled')
    expect(socket.frames).toHaveLength(1)
    const sent = adapter.send(peer, { file, kind: 'record', face: 1 }, signal)
    const encoded = await readFile(file, 'base64')
    await vi.waitFor(() => expect(socket.frames[1]).toEqual({ action: 'send_private_msg', echo: expect.any(String),
      params: { user_id: 42, message: [{ type: 'face', data: { id: '1' } }, { type: 'record', data: { file: `base64://${encoded}` } }] } }))
    socket.ack(1, { message_id: -11 })
    expect(await sent).toBe('-11')
  } finally { await stop() }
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

it('retires cancelled and disconnected actions', async () => {
  const { adapter, socket, signal, stop } = start()
  try {
    await socket.login()
    const cancel = new AbortController()
    const users = adapter.contacts('user', cancel.signal)
    cancel.abort()
    await expect(users).rejects.toMatchObject({ name: 'AbortError' })
    socket.ack(1, [])
    const sending = adapter.send({ kind: 'user', id: '42' }, { text: 'once' }, signal)
    await vi.waitFor(() => expect(socket.frames[2]?.action).toBe('send_private_msg'))
    socket.close()
    await expect(sending).rejects.toThrow('OneBot 11 disconnected')
  } finally { await stop() }
})
