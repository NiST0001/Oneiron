import { access, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { extname, join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { expand } from '../../../../src/main/bots/channels/onebot11/related'
import type { Account, IncomingText } from '../../../../src/main/bots/channels/adapter'
import { parseMessage, segments, withMedia } from '../../../../src/main/bots/channels/onebot11/messages'

const account: Account = { botId: 'bot', provider: 'onebot11', appId: '123', secret: '' }
const direct = { post_type: 'message', message_type: 'private', message_id: -9, time: 1234,
  self_id: 123, user_id: 456, sender: { nickname: '小明' }, message: '你好👋' }
const group = { ...direct, message_type: 'group', group_id: 789, sender: { nickname: '小明', card: '群名片' } }

afterEach(() => { vi.unstubAllGlobals() })

it('maps private sender and event identity, excluding other logins, notices and echoes', () => {
  expect(parseMessage(direct, { ...account, groupMode: 'off' })).toMatchObject({ kind: 'direct', id: '-9',
    sender: '456', conversation: '456', nickname: '小明', text: '你好👋', timestamp: 1234000 })
  for (const patch of [{ post_type: 'message_sent' }, { post_type: 'notice' }, { self_id: 111 }, { user_id: '123' }]) {
    expect(parseMessage({ ...direct, ...patch }, account)).toBeUndefined()
  }
})

it('distinguishes directed group messages from optional chatter and literal CQ-like text', () => {
  const mention = { ...group, message: [{ type: 'at', data: { qq: 123 } }, { type: 'text', data: { text: ' 你好' } }] }
  expect(parseMessage(mention, account)).toMatchObject({ kind: 'group', sender: '456', conversation: '789', nickname: '群名片', text: '你好' })
  expect(parseMessage(mention, { ...account, groupMode: 'auto' })?.optionalReply).toBeFalsy()
  expect(parseMessage(mention, { ...account, groupMode: 'off' })).toBeUndefined()
  for (const message of ['你好', '[CQ:at,qq=all]你好', '[CQ:at,qq=321]你好', '&#91;CQ:at,qq=123&#93;',
    [{ type: 'text', data: { text: '[CQ:at,qq=123]' } }]]) {
    expect(parseMessage({ ...group, message }, account)).toBeUndefined()
    expect(parseMessage({ ...group, message }, { ...account, groupMode: 'auto' })?.optionalReply).toBe(true)
  }
})

it('applies room overrides and preserves bare mentions for the group scheduler', () => {
  const mention = { ...group, message: '[CQ:at,qq=123]' }
  for (const mode of ['read', 'silent', 'auto'] as const) {
    const configured: Account = { ...account, groupMode: 'off', rooms: { '789': { mode } } }
    expect(parseMessage(group, configured)?.optionalReply).toBe(true)
    expect(parseMessage(mention, configured)?.text).toBe('[提及机器人]')
    expect(parseMessage(mention, configured)?.optionalReply).toBeFalsy()
    expect(parseMessage({ ...mention, group_id: 790 }, configured)).toBeUndefined()
  }
  expect(parseMessage(mention, { ...account, rooms: { '789': { mode: 'off' } } })).toBeUndefined()
})

it('decodes CQ parameters once and preserves reply, face and media order like array segments', () => {
  const raw_message = '[CQ:reply,id=-4][CQ:at,qq=123]A&amp;B&#91;x&#93;&amp;#91;[CQ:face,id=0]'
    + '[CQ:image,file=a.gif,url=https://cdn.invalid/a?x=a&#44;b&amp;y=z=1]'
  const fromCQ = parseMessage({ ...group, message: undefined, raw_message }, account)
  expect(fromCQ).toEqual(parseMessage({ ...group, message: [
    { type: 'reply', data: { id: -4 } }, { type: 'at', data: { qq: '123' } },
    { type: 'text', data: { text: 'A&B[x]&#91;' } }, { type: 'face', data: { id: 0 } },
    { type: 'image', data: { file: 'a.gif', url: 'https://cdn.invalid/a?x=a,b&y=z=1' } }
  ] }, account))
  expect(fromCQ?.quoteId).toBe('-4')
  expect(fromCQ?.text).toBe('[引用消息 -4]A&B[x]&#91;[表情 0][GIF]')
  expect(fromCQ?.media?.[0]?.mime).toBe('image/gif')
})

it('expands nested forwards and same-chat quotes without treating forwarded mentions as triggers', async () => {
  const source = { call: vi.fn(async (action, params) => {
    if (action === 'get_msg') return { message_id: 7, message_type: 'group', group_id: 789, user_id: 42, message: '[CQ:image,file=q.jpg]' }
    return { messages: [{ sender: { user_id: 51, nickname: '小王' }, message: params.id === 'a'
      ? '[CQ:at,qq=123][CQ:forward,id=b]' : '[CQ:image,file=inner.gif][CQ:forward,id=a]' }] }
  }) }
  const message: IncomingText = { ...parseMessage({ ...group, message: '[CQ:at,qq=123][CQ:reply,id=7][CQ:forward,id=a]' }, account)! }
  await expand(source as any, account, message, new AbortController().signal)
  expect(message.media?.map(m => m.fileId)).toEqual(['inner.gif', 'q.jpg'])
  expect(message.text).toContain('小王')
  expect(source.call).toHaveBeenCalledTimes(3)
  const muted = { ...message, text: '[合并转发]', media: [] }
  await expand(source as any, { ...account, settings: { images: false } }, muted, new AbortController().signal)
  expect(muted.text).toContain('小王')
  expect(muted.media).toEqual([])
  const other = { ...message, conversation: '1', forwards: [], media: [] }
  await expand(source as any, account, other, new AbortController().signal)
  expect(other.media).toEqual([])
})

it('uses only remote media addresses and releases the temporary files after use', async () => {
  const message = parseMessage({ ...direct, message: [
    { type: 'image', data: { file: '/local/photo.png' } }, { type: 'record', data: { url: 'file:///local/audio.wav' } },
    { type: 'image', data: { url: 'https://cdn.invalid/image', file: 'photo.png' } },
    { type: 'mface', data: { url: 'https://cdn.invalid/sticker.gif' } },
    { type: 'video', data: { url: 'https://cdn.invalid/video' } },
    { type: 'record', data: { file: 'https://cdn.invalid/voice.amr' } },
    { type: 'file', data: { url: '//cdn.invalid/file', name: 'doc.pdf' } }
  ] }, account)!
  expect(message.text).toBe('[图片][GIF][视频][语音][PDF]')
  const fetch = vi.fn(async (url: string) => new Response(url))
  vi.stubGlobal('fetch', fetch)
  const files = await withMedia(message.media!, new AbortController().signal, async paths => {
    expect(paths.map(path => extname(path))).toEqual(['.png', '.gif', '.mp4', '.amr', '.pdf'])
    expect(await readFile(paths[0]!, 'utf8')).toBe('https://cdn.invalid/image')
    return paths
  })
  expect(fetch).toHaveBeenCalledTimes(5)
  await expect(access(files[0]!)).rejects.toMatchObject({ code: 'ENOENT' })
})

it('keeps outgoing text literal and encodes only explicit local media as base64', async () => {
  const text = '/help [CQ:at,qq=all][CQ:image,file=/local/photo.png]'
  expect(await segments({ text, face: 0 })).toEqual([{ type: 'text', data: { text } }, { type: 'face', data: { id: '0' } }])
  const dir = await mkdtemp(join(tmpdir(), 'oneiron-onebot11-'))
  try {
    const file = join(dir, 'sample')
    await writeFile(file, Buffer.from([0, 1, 255]))
    for (const kind of ['image', 'video', 'record'] as const) {
      expect(await segments({ file, kind })).toEqual([{ type: kind, data: { file: 'base64://AAH/' } }])
    }
  } finally {
    await rm(dir, { recursive: true, force: true })
  }
})
