import type { Account, ChannelMedia, IncomingText } from '../adapter'
import { qqMedia, qqMediaLabel } from '../qq-media'
import { groupSettings } from '../settings'

export function parseMessage(message: any, account: Account): IncomingText | undefined {
  const scene = message?.message_scene ?? (message?.group && message.group_member ? 'group' : message?.friend ? 'friend' : undefined)
  const group = scene === 'group'
  if (!group && scene !== 'friend') return
  const sender = String(message.sender_id ?? ''), conversation = String(message.peer_id ?? '')
  if (!sender || !conversation || sender === account.appId || (!group && sender !== conversation)
    || !Number.isSafeInteger(message.message_seq) || !Array.isArray(message.segments)) return
  const mode = group ? groupSettings(account, conversation).mode : undefined
  if (mode === 'off') return
  const media: ChannelMedia[] = []
  let text = '', mentioned = false, quoteId: string | undefined
  for (const segment of message.segments) {
    const type = segment?.type, data = segment?.data
    if (!data) continue
    switch (type) {
      case 'text': text += data.text ?? ''; break
      case 'mention':
        if (String(data.user_id) === account.appId) mentioned = true
        else text += '@' + data.user_id
        break
      case 'mention_all': text += '@全体成员'; break
      case 'reply':
        if (data.message_seq != null) quoteId ??= String(data.message_seq)
        text += quoteId ? `[引用消息 ${quoteId}]` : '[引用消息]'
        break
      case 'face': text += `[表情 ${data.face_id}]`; break
      case 'market_face': text += data.summary?.trim() || '[表情]'; break
      case 'forward': text += '[转发消息]'; break
      case 'file': text += `[文件 ${data.file_name}]`; break
      case 'image': case 'record': case 'video': {
        const content_type = type === 'record' ? 'voice' : type
        const item = qqMedia([{ url: data.temp_url, content_type }])[0]
        if (item) {
          media.push(item)
          text += qqMediaLabel(item)
        }
        break
      }
    }
  }
  const optionalReply = group && !mentioned
  text = text.trim() || (mentioned ? '[提及机器人]' : '')
  if (!text || (optionalReply && mode === 'mention')) return
  const member = message.group_member, friend = message.friend
  return { id: String(message.message_seq), kind: group ? 'group' : 'direct', sender, conversation, text,
    nickname: member?.card || member?.nickname || friend?.remark || friend?.nickname,
    timestamp: message.time == null ? Date.now() : message.time * 1000,
    ...(quoteId && { quoteId }), ...(optionalReply && { optionalReply }), ...(media.length && { media }) }
}
