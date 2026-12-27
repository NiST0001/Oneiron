import { desktopAttachmentMimeType } from '../../../../shared/desktop-protocol/native-attachments'
import type { Account, ChannelMedia, IncomingText, Outgoing } from '../adapter'
import { qqMediaLabel } from '../qq-media'
import { groupSettings } from '../settings'

type Segment = { type: string; data: Record<string, string> }

// Standard segments provide only a file ID. get_file supplies the actual name after admission.
const mediaNames = new Map(Object.entries({
  image: 'image.jpg', voice: 'voice.silk', audio: 'audio.mp3', video: 'video.mp4', file: 'file'
}))

function attachment({ type, data }: Segment): ChannelMedia | undefined {
  const fallback = mediaNames.get(type)
  if (!fallback || !data.file_id) return
  const name = data.name || data['qq.name'] || fallback
  const mime = desktopAttachmentMimeType(name) ?? desktopAttachmentMimeType(fallback) ?? 'application/octet-stream'
  return { fileId: data.file_id, url: '', name, mime }
}

export function parseMessage(event: any, account: Account): IncomingText | undefined {
  if (event?.type !== 'message' || event.self?.platform !== 'qq' || event.self.user_id !== account.appId) return
  const group = event.detail_type === 'group'
  if (!group && event.detail_type !== 'private') return
  const { message_id: id, user_id: sender, message } = event
  const conversation = group ? event.group_id : sender
  if (!id || !sender || sender === account.appId || !conversation || !Array.isArray(message)) return

  const mode = group ? groupSettings(account, conversation).mode : undefined
  if (mode === 'off') return
  const media: ChannelMedia[] = []
  let quoteId: string | undefined
  let text = '', mentioned = false
  for (const part of message) {
    if (!part?.data) continue
    const d = part.data
    switch (part.type) {
      case 'text': text += d.text ?? ''; break
      case 'mention':
        if (d.user_id === account.appId) mentioned = true
        else text += `@${d.user_id}`
        break
      case 'mention_all': text += '@全体成员'; break
      case 'reply':
        if (d.message_id) quoteId ??= d.message_id
        text += d.message_id ? `[引用消息 ${d.message_id}]` : '[引用消息]'
        break
      case 'qq.face': text += `[表情 ${d.id}]`; break
      case 'location': text += `[位置 ${d.title} ${d.content} (${d.latitude}, ${d.longitude})]`; break
      default: {
        const item = attachment(part)
        if (item) {
          media.push(item)
          text += item.mime === 'application/octet-stream' ? '[文件]' : qqMediaLabel(item)
        }
      }
    }
  }
  const optionalReply = group && !mentioned
  if (optionalReply && mode === 'mention') return
  text = text.trim() || (group && mentioned ? '[提及机器人]' : '')
  if (!text) return
  return { id, kind: group ? 'group' : 'direct', conversation, sender, text,
    nickname: event['qq.sender']?.card?.trim() || event['qq.card']?.trim() || event['qq.sender']?.nickname || event['qq.nickname'] || undefined,
    timestamp: Number.isFinite(event.time) ? Math.trunc(event.time * 1000) : Date.now(),
    ...(group && quoteId ? { quoteId } : {}), ...(optionalReply ? { optionalReply } : {}), ...(media.length ? { media } : {}) }
}

export async function segments(input: Outgoing, upload: (file: string) => Promise<string>): Promise<Segment[]> {
  const result: Segment[] = []
  if (input.text) result.push({ type: 'text', data: { text: input.text } })
  if (input.face != null) result.push({ type: 'qq.face', data: { id: String(input.face) } })
  if (input.file) {
    const type = input.kind === 'record' ? 'voice' : input.kind ?? 'image'
    result.push({ type, data: { file_id: await upload(input.file) } })
  }
  return result
}
