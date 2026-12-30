import { expect, it, vi } from 'vitest'
import type { Account } from '../../../../src/main/bots/channels/adapter'
import { parseMessage, segments } from '../../../../src/main/bots/channels/onebot/messages'

const account: Account = { botId: 'bot', provider: 'onebot12', appId: '123', secret: '' }
const self = { platform: 'qq', user_id: '123' }
const direct = { id: 'event-9', type: 'message', detail_type: 'private', sub_type: '', message_id: 'msg-9',
  time: 1234.56789, self, user_id: '456', 'qq.nickname': '小明', alt_message: '替代文字',
  message: [{ type: 'text', data: { text: '你好👋' } }] }
const group = { ...direct, detail_type: 'group', group_id: '789', 'qq.card': '群名片' }
const mention = { type: 'mention', data: { user_id: account.appId } }

it('uses OneBot 12 message identity and accepts only the bound login and supported conversations', () => {
  expect(parseMessage(direct, { ...account, groupMode: 'off' })).toMatchObject({ kind: 'direct', id: 'msg-9',
    sender: '456', conversation: '456', nickname: '小明', text: '你好👋', timestamp: 1234567 })
  for (const patch of [{ type: 'notice' }, { detail_type: 'channel' }, { self: undefined },
    { self: { ...self, platform: 'other' } }, { self: { ...self, user_id: '111' } }, { user_id: '123' },
    { message_id: undefined }, { message: '你好' }, { message: [] }]) {
    expect(parseMessage({ ...direct, ...patch }, account)).toBeUndefined()
  }
})

it('distinguishes directed group messages from optional chatter, other mentions and literal markup', () => {
  const directed = { ...group, message: [mention, ...direct.message] }
  expect(parseMessage(directed, account)).toMatchObject({ kind: 'group', sender: '456', conversation: '789', nickname: '群名片', text: '你好👋' })
  expect(parseMessage(directed, { ...account, groupMode: 'auto' })?.optionalReply).toBeFalsy()
  expect(parseMessage(directed, { ...account, groupMode: 'off' })).toBeUndefined()
  const chatter = { ...group, message: [{ type: 'mention_all', data: {} }, { type: 'mention', data: { user_id: '321' } },
    { type: 'text', data: { text: '[CQ:at,qq=123]&amp;' } }] }
  expect(parseMessage(chatter, account)).toBeUndefined()
  expect(parseMessage(chatter, { ...account, groupMode: 'auto' })).toMatchObject({
    optionalReply: true, text: '@全体成员@321[CQ:at,qq=123]&amp;'
  })
})

it.each(['read', 'auto', 'silent'] as const)('honours %s overrides and keeps a bare mention directed', mode => {
  const bound: Account = { ...account, groupMode: 'off', rooms: { '789': { mode } } }
  expect(parseMessage(group, bound)?.optionalReply).toBe(true)
  expect(parseMessage({ ...group, group_id: 'other' }, bound)).toBeUndefined()
  const ping = parseMessage({ ...group, message: [mention] }, bound)
  expect(ping?.text).toBe('[提及机器人]')
  expect(ping?.optionalReply).toBeFalsy()
})

it('preserves replies, platform faces and deferred file IDs in message order', () => {
  const parsed = parseMessage({ ...group, message: [
    { type: 'reply', data: { message_id: 'old-4', user_id: '321' } }, mention,
    { type: 'qq.face', data: { id: '0' } }, { type: 'image', data: { file_id: 'a', name: 'photo.gif' } },
    { type: 'voice', data: { file_id: 'b' } }, { type: 'audio', data: { file_id: 'c', name: 'music.wav' } },
    { type: 'video', data: { file_id: 'd' } }, { type: 'file', data: { file_id: 'e' } },
    { type: 'file', data: { file_id: 'f', name: 'report.pdf' } }, { type: 'image', data: { url: 'https://cdn.invalid/image' } }
  ] }, account)
  expect(parsed?.quoteId).toBe('old-4')
  expect(parsed?.text).toBe('[引用消息 old-4][表情 0][GIF][语音][语音][视频][文件][PDF]')
  expect(parsed?.media).toEqual([
    { fileId: 'a', url: '', name: 'photo.gif', mime: 'image/gif' },
    { fileId: 'b', url: '', name: 'voice.silk', mime: 'audio/silk' },
    { fileId: 'c', url: '', name: 'music.wav', mime: 'audio/wav' },
    { fileId: 'd', url: '', name: 'video.mp4', mime: 'video/mp4' },
    { fileId: 'e', url: '', name: 'file', mime: 'application/octet-stream' },
    { fileId: 'f', url: '', name: 'report.pdf', mime: 'application/pdf' }
  ])
})

it('keeps text literal and references each uploaded file by its returned ID', async () => {
  const upload = vi.fn(async (file: string) => `id:${file}`)
  const text = '/help [CQ:at,qq=all]'
  expect(await segments({ text, face: 0 }, upload)).toEqual([
    { type: 'text', data: { text } }, { type: 'qq.face', data: { id: '0' } }
  ])
  expect(upload).not.toHaveBeenCalled()
  for (const kind of ['image', 'video', 'record'] as const) {
    expect(await segments({ file: kind, kind }, upload)).toEqual([
      { type: kind === 'record' ? 'voice' : kind, data: { file_id: `id:${kind}` } }
    ])
  }
  expect(upload).toHaveBeenCalledTimes(3)
})
