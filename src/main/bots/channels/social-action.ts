import type { ChannelChatRequest } from '../../../shared/bots'
import { nativeAttachmentMimeType } from '../../../shared/desktop-protocol/native-attachments'
import type { IncomingText, Outgoing, Peer, ReplyPart, TextAdapter } from './adapter'

export type Pictures = { input: Outgoing; count: number }
type RecordPost = (part: ReplyPart, pictures?: Pictures) => void

export function sentPictures({ input, count }: Pictures, author: string) {
  return Array.from({ length: count }, (_, i) => {
    const picture = input.pictures?.[i]
    const file = picture && 'file' in picture ? picture.file : input.file
    const mime = file ? nativeAttachmentMimeType(file) : picture && 'face' in picture ? 'image/gif' : undefined
    return { url: '', name: '', mime: mime ?? 'image/jpeg', author,
      face: picture && 'face' in picture ? picture.face : undefined }
  })
}

// A platform receipt survives cancellation. Its caller owns either the outbound row or the triggering turn.
export async function sendPost(adapter: TextAdapter, peer: Peer, input: Outgoing, signal: AbortSignal,
  active: () => boolean, record: RecordPost, pictureCount?: number) {
  const receipt = await adapter.send!(peer, input, signal, active)
  const { id: messageId, refIdx } = typeof receipt === 'string' ? { id: receipt, refIdx: undefined } : receipt
  const { text, face, kind } = input
  const summary = pictureCount === undefined
    ? [text, face != null && '[表情 ' + face + ']', kind && '[' + kind + ']'].filter(Boolean).join(' ')
    : '[图片]'.repeat(pictureCount) + (text ? ' ' + text : '')
  const count = pictureCount ?? (kind === 'image' && input.file ? 1 : 0)
  record({ id: messageId, text: summary, ...(refIdx !== undefined && { refIdx }) }, count ? { input, count } : undefined)
  return { messageId, ...(refIdx && { refIdx }) }
}

export async function chatPost(adapter: TextAdapter, current: IncomingText, request: ChannelChatRequest, signal: AbortSignal,
  active: () => boolean, record: RecordPost, checkRead?: () => void) {
  const { result, sent } = await adapter.chat!(current, request, signal, active)
  if (sent) record(sent)
  else checkRead?.()
  return result
}
