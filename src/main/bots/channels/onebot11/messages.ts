import { readFile } from 'node:fs/promises'
import type { Account, ChannelMedia, IncomingText, Outgoing } from '../adapter'
import { qqMedia, qqMediaLabel } from '../qq-media'
import { groupSettings } from '../settings'

export { withQQMedia as withMedia } from '../qq-media'

type Segment = { type: string; data: Record<string, string | number> }

function decode(text: string, parameter = false) {
  if (parameter) text = text.replaceAll('&#44;', ',')
  return text.replaceAll('&#91;', '[').replaceAll('&#93;', ']').replaceAll('&amp;', '&')
}

// Split before decoding: escaped CQ markup stays literal, as does every array text segment.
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
  // A OneBot file can be a cache path on a different machine. Only use it as a format hint.
  const url = [data.url, data.file].find((value): value is string => typeof value === 'string' && /^(?:https?:)?\/\//i.test(value))
  if (!url) return
  const filename = String(data.name || data.file || '').split(/[?#]/)[0]!.split(/[\\/]/).pop()
  return qqMedia([{ url, content_type, filename }])[0]
}

export function parseMessage(data: any, account: Account): IncomingText | undefined {
  if (data?.post_type !== 'message' || (data.self_id != null && String(data.self_id) !== account.appId)) return
  const group = data.message_type === 'group'
  if (!group && data.message_type !== 'private') return
  const sender = String(data.user_id ?? data.sender?.user_id ?? '')
  const conversation = group ? String(data.group_id ?? '') : sender
  const id = String(data.message_id ?? '')
  if (!id || !sender || sender === account.appId || !conversation) return

  const mode = group ? groupSettings(account, conversation).mode : undefined
  if (mode === 'off') return
  const message = data.message ?? data.raw_message
  const parts: Iterable<Segment> = Array.isArray(message) ? message : cq(typeof message === 'string' ? message : '')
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
          text += qqMediaLabel(item)
        } else if (part.type === 'mface') text += d.summary || '[表情]'
      }
    }
  }
  const optionalReply = group && !mentioned
  if (optionalReply && mode === 'mention') return
  text = text.trim() || (group && mentioned ? '[提及机器人]' : '')
  if (!text) return
  return { id, kind: group ? 'group' : 'direct', conversation, sender, text,
    nickname: data.sender?.card?.trim() || data.sender?.nickname || undefined,
    timestamp: Number.isFinite(data.time) ? data.time * 1000 : Date.now(),
    ...(quoteId ? { quoteId } : {}), ...(optionalReply ? { optionalReply } : {}), ...(media.length ? { media } : {}) }
}

export async function segments(input: Outgoing): Promise<unknown[]> {
  const result: Segment[] = []
  if (input.text) result.push({ type: 'text', data: { text: input.text } })
  if (input.face != null) result.push({ type: 'face', data: { id: String(input.face) } })
  if (input.file) {
    const file = `base64://${await readFile(input.file, 'base64')}`
    result.push({ type: input.kind ?? 'image', data: { file } })
  }
  return result
}
