import { readFile } from 'node:fs/promises'
import { desktopAttachmentMimeType } from '../../../../shared/desktop-protocol/native-attachments'
import type { Account, ChannelMedia, IncomingText, Outgoing } from '../adapter'
import { qqMedia, qqMediaLabel } from '../qq-media'
import { groupSettings } from '../settings'

function escape(text: string) {
  return text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
}

const entities: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" }
function decode(text: string) {
  return text.replace(/&(amp|lt|gt|quot|apos|#(?:x[\da-fA-F]+|\d+));/g, (raw, code: string) => {
    if (!code.startsWith('#')) return entities[code]!
    const value = Number(code.slice(1).replace(/^x/, '0x'))
    return value <= 0x10ffff ? String.fromCodePoint(value) : raw
  })
}

const mediaTypes = new Map(Object.entries({ img: 'image', audio: 'voice', video: 'video', file: 'file' }))

function parseContent(source: string, self: string) {
  const media: ChannelMedia[] = []
  let quoteId: string | undefined
  let text = '', mentioned = false, skip = 0, start = 0
  // Tokenize before unescaping so literal markup stays text. Ignore the contents of
  // quotes, forwarded messages and element fallbacks, including embedded mentions.
  for (const match of source.matchAll(/<(\/?)([\w:-]+)((?:[^<>"']|"[^"]*"|'[^']*')*)>/g)) {
    if (!skip) text += decode(source.slice(start, match.index))
    start = match.index + match[0].length
    const tag = match[2]!, body = match[3]!
    if (match[1]) {
      if (skip) skip--
      continue
    }
    const paired = !body.endsWith('/')
    if (skip) {
      if (paired) skip++
      continue
    }
    const attrs: Record<string, string> = {}
    for (const attr of body.matchAll(/([\w:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) attrs[attr[1]!] = decode(attr[2] ?? attr[3]!)
    switch (tag) {
      case 'at':
        if (attrs.type === 'all') text += '@全体成员'
        else if (attrs.type === 'here') text += '@在线成员'
        else if (attrs.role) text += `@${attrs.name || attrs.role}`
        else if (attrs.id === self) mentioned = true
        else if (attrs.id || attrs.name) text += `@${attrs.id || attrs.name}`
        break
      case 'quote':
        if (attrs.id) quoteId ??= attrs.id
        text += attrs.id ? `[引用消息 ${attrs.id}]` : '[引用消息]'
        break
      case 'message': text += '[转发消息]'; break
      case 'face': text += attrs.id ? `[表情 ${attrs.id}]` : '[表情]'; break
      case 'br': text += '\n'; break
      default: {
        const content_type = mediaTypes.get(tag)
        // Keep children of formatting tags and luckylillia-ntqq:market-face (nested img).
        if (!content_type) continue
        const url = attrs.src
        if (!url || !/^(?:https?:)?\/\//i.test(url)) break
        const item = qqMedia([{ url, filename: attrs.title || attrs.name, content_type }])[0]
        if (item) {
          media.push(item)
          text += qqMediaLabel(item)
        }
      }
    }
    if (paired) skip = 1
  }
  if (!skip) text += decode(source.slice(start))
  return { text: text.trim(), mentioned, media, quoteId }
}

export function parseMessage(event: any, account: Account): IncomingText | undefined {
  if (event?.type !== 'message-created' || (event.login?.platform ?? event.platform) !== 'ntqq'
    || String(event.login?.user?.id ?? event.self_id) !== account.appId) return
  const { channel, message, member } = event
  const group = channel?.type === 0
  if (!group && channel?.type !== 1) return
  const user = event.user ?? member?.user ?? message?.user
  const sender = String(user?.id ?? ''), id = String(message?.id ?? ''), channelId = String(channel.id ?? '')
  if (!sender || sender === account.appId || !id || !channelId || typeof message.content !== 'string') return
  const mode = group ? groupSettings(account, channelId).mode : undefined
  if (mode === 'off') return
  const { text: body, mentioned, media, quoteId } = parseContent(message.content, account.appId)
  const optionalReply = group && !mentioned
  const text = body || (group && mentioned ? '[提及机器人]' : '')
  if (!text || (optionalReply && mode === 'mention')) return
  return { id, channelId, kind: group ? 'group' : 'direct', conversation: group ? channelId : sender, sender, text,
    nickname: member?.nick?.trim() || user.nick || user.name || undefined,
    timestamp: event.timestamp ?? message.created_at ?? Date.now(),
    ...(group && quoteId ? { quoteId } : {}), ...(optionalReply ? { optionalReply } : {}), ...(media.length ? { media } : {}) }
}

export async function content(input: Outgoing, replyId?: string): Promise<string> {
  let result = replyId ? `<quote id="${escape(replyId).replaceAll('"', '&quot;')}"/>` : ''
  if (input.text) result += escape(input.text)
  if (input.face != null) result += `<face id="${input.face}" platform="ntqq"/>`
  if (input.file) {
    const tag = input.kind === 'record' ? 'audio' : input.kind === 'video' ? 'video' : 'img'
    const mime = desktopAttachmentMimeType(input.file) ?? 'application/octet-stream'
    result += `<${tag} src="data:${mime};base64,${await readFile(input.file, 'base64')}"/>`
  }
  return result
}
