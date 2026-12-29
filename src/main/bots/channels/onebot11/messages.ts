import { desktopAttachmentMimeType } from '../../../../shared/desktop-protocol/native-attachments'
import { readFile } from 'node:fs/promises'
import type { Account, ChannelMedia, IncomingText, Outgoing } from '../adapter'
import { qqMedia, qqMediaLabel } from '../qq-media'
import { groupSettings } from '../settings'
import { channelEvent } from './events'

export { withQQMedia as withMedia } from '../qq-media'

type Segment = { type: string; data: Record<string, string | number> }

function decode(text: string, parameter = false) {
  if (parameter) text = text.replaceAll('&#44;', ',')
  return text.replaceAll('&#91;', '[').replaceAll('&#93;', ']').replaceAll('&amp;', '&')
}

// Split before decoding: escaped CQ markup stays literal, as does every array text segment.
export function messageSegments(message: unknown): Segment[] {
  return Array.isArray(message) ? message : [...cq(typeof message === 'string' ? message : '')]
}

function* cq(message: string): Generator<Segment> {
  let start = 0
  for (const match of message.matchAll(/\[CQ:(\w+)(,[^[\]]*)?\]/g)) {
    if (match.index > start) yield { type: 'text', data: { text: decode(message.slice(start, match.index)) } }
    const data: Segment['data'] = {}
    for (const pair of match[2]?.split(',') ?? []) {
      const index = pair.indexOf('=')
      if (index > 0) data[pair.slice(0, index)] = decode(pair.slice(index + 1), true)
    }
    yield { type: match[1]!, data }
    start = match.index + match[0].length
  }
  if (start < message.length) yield { type: 'text', data: { text: decode(message.slice(start)) } }
}

const mediaTypes = new Map(Object.entries({ image: 'image', mface: 'image', video: 'video', record: 'voice', file: 'file' }))

function attachment({ type, data }: Segment) {
  const content_type = mediaTypes.get(type)
  if (!content_type) return
  let url = [data.url, data.file].find((value): value is string => typeof value === 'string' && /^(?:https?:)?\/\//i.test(value))
  const emoji = String(data.emoji_id ?? '')
  if (!url && type === 'mface' && /^[a-f0-9]{32}$/i.test(emoji)) {
    url = `https://gxh.vip.qq.com/club/item/parcel/item/${emoji.slice(0, 2)}/${emoji}/raw200.gif`
  }
  const file = String(data.file || '')
  const filename = String(data.file_name || data.name || file).split(/[?#]/)[0]!.split(/[\\/]/).pop()
  if (content_type !== 'image') {
    if (url) return qqMedia([{ url, content_type, filename }])[0]
    const fileId = String(data.file_id || file)
    if (fileId && (type === 'record' || type === 'video')) {
      return { fileId, url: '', name: filename || fileId, mime: type === 'record' ? 'audio/wav' : 'video/mp4' }
    }
    return
  }
  // Remote cache names are opaque OneBot handles, never host filesystem paths.
  const fileId = String(data.file_id || (file !== url && !/[\\/]/.test(file) ? file : ''))
  if (!url && !fileId) return
  const item: ChannelMedia = url ? qqMedia([{ url, content_type, filename }])[0]!
    : { url: '', name: filename || fileId, mime: desktopAttachmentMimeType(filename || fileId) ?? 'image/jpeg' }
  if (fileId) item.fileId = fileId
  if (type === 'mface' && emoji && data.emoji_package_id && data.key) {
    item.face = { emoji_id: emoji, emoji_package_id: String(data.emoji_package_id), key: String(data.key), summary: String(data.summary ?? '') }
  }
  return item
}

export function parseMessage(data: any, account: Account): IncomingText | undefined {
  if (!data || (data.self_id != null && String(data.self_id) !== account.appId)) return
  if (data.post_type === 'notice' || data.post_type === 'request') return channelEvent(data)
  if (data.post_type !== 'message') return
  const group = data.message_type === 'group'
  if (!group && data.message_type !== 'private') return
  const sender = String(data.user_id ?? data.sender?.user_id ?? '')
  const conversation = group ? String(data.group_id ?? '') : sender
  const id = String(data.message_id ?? '')
  if (!id || !sender || sender === account.appId || !conversation) return

  const mode = group ? groupSettings(account, conversation).mode : undefined
  if (mode === 'off') return
  const { text: body, media, forwards, quoteId, mentioned } = messageParts(data.message ?? data.raw_message, account)
  const optionalReply = group && !mentioned
  if (optionalReply && mode === 'mention') return
  const text = body.trim() || (group && mentioned ? '[提及机器人]' : '')
  if (!text) return
  return { id, kind: group ? 'group' : 'direct', conversation, sender, text,
    nickname: data.sender?.card?.trim() || data.sender?.nickname || undefined,
    timestamp: Number.isFinite(data.time) ? data.time * 1000 : Date.now(),
    ...(forwards.length ? { forwards } : {}),
    ...(quoteId ? { quoteId } : {}), ...(optionalReply ? { optionalReply } : {}), ...(media.length ? { media } : {}) }
}

export function messageParts(message: unknown, account: Account) {
  const forwards: string[] = []
  const parts = messageSegments(message)
  const media: ChannelMedia[] = []
  let quoteId: string | undefined
  let text = '', mentioned = false
  for (const part of parts) {
    if (!part?.data) continue
    const d = part.data
    switch (part.type) {
      case 'text': text += d.text ?? ''; break
      case 'at':
        if (String(d.qq) === account.appId) mentioned = true
        else text += `@${d.qq === 'all' ? '全体成员' : d.qq}`
        break
      case 'forward': {
        const id = String(d.id || d.res_id || d.forward_id || '')
        if (id) forwards.push(id)
        text += id ? '[合并转发]' : '[合并转发缺少资源编号]'
        break
      }
      case 'reply': {
        const reply = String(d.id ?? '')
        if (reply) quoteId ??= reply
        text += reply ? `[引用消息 ${reply}]` : '[引用消息]'
        break
      }
      case 'face': text += `[表情 ${d.id}]`; break
      default: {
        const item = attachment(part)
        if (item) {
          media.push(item)
          text += qqMediaLabel(item) + (part.type === 'mface' && d.summary ? String(d.summary) : '')
        } else if (part.type === 'file') text += '[文件 ' + (d.name || d.file_name || d.file || '') + ']'
        else if (part.type === 'mface') text += d.summary || '[表情]'
      }
    }
  }
  return { text, media, quoteId, mentioned, forwards }
}

export async function segments(input: Outgoing): Promise<unknown[]> {
  const result: Segment[] = []
  if (input.text) result.push({ type: 'text', data: { text: input.text } })
  if (input.face != null) result.push({ type: 'face', data: { id: String(input.face) } })
  if (input.file) {
    const file = `base64://${await readFile(input.file, 'base64')}`
    result.push({ type: input.kind ?? 'image', data: { file } })
  }
  for (const picture of input.pictures ?? []) {
    if ('face' in picture) result.push({ type: 'mface', data: picture.face })
    else {
      const bytes = 'file' in picture ? await readFile(picture.file) : picture.bytes
      result.push({ type: 'image', data: { file: 'base64://' + bytes.toString('base64') } })
    }
  }
  return result
}
