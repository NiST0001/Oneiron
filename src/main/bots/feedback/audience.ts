import type { BotOperation } from '../../../shared/bots'
import { personKey } from '../thinking/identity'
import { channelPersonId, channelTopic } from '../channels/identity'
import { singlePost } from '../channels/replies'
import type { GroupTurn } from '../groups'
import { startsTurn } from '../groups/context'

export interface Receipt { id: string; person?: string; room?: string; at: number; text: string; written?: string; messageId?: string; refIdx?: string }
export interface Speaker { quoteId?: string; person: string; profileId?: string; replyId: string; room?: string; seq?: number; at?: number }

// Match the actual chat and recipient before resolving any cross-chat learning aliases.
export function matchesReceipt(r: Receipt, speaker: Speaker) {
  if (!r.room && r.id.startsWith('[')) return false // Legacy QQ receipt without a chat.
  if (r.room !== speaker.room || (r.person ? r.person !== speaker.person : !r.room)) return false
  const { quoteId, at } = speaker
  if (quoteId && (r.messageId ?? r.id) !== quoteId && r.refIdx !== quoteId) return false
  // Some bridges timestamp incoming replies in whole seconds; receipts use local milliseconds.
  return at === undefined || r.at <= at || (!!quoteId && !!r.messageId && at === Math.floor(r.at / 1000) * 1000)
}

// Resolve the destination once for both pre-send feedback and the confirmed receipt.
export function destination(op: BotOperation) {
  if (op.action === 'group' && !op.turnId && op.request.operation === 'send') {
    const { groupId: room, text, images } = op.request
    return { room, written: text?.trim() ?? '', text: text?.trim() || (images?.length ? '[图片]' : '') }
  }
  const post = op.action === 'outreach' && op.request.operation === 'send' ? op.request
    : (op.action === 'channelChat' || op.action === 'replyImage') &&
      ['send', 'forward', 'stickerSend'].includes(op.request.operation ?? 'send') && op.request.target
      ? { ...op.request.target, provider: 'onebot11' as const, text: op.request.text } : undefined
  if (!post) return
  const { provider = 'onebot12', appId, kind, id } = post
  const direct = kind === 'user'
  const message = { kind: direct ? 'direct' as const : 'group' as const, conversation: id, sender: direct ? id : '' }
  const account = { provider, appId }
  const request = op.action === 'channelChat' || op.action === 'outreach' ? op.request : undefined
  const written = request?.operation === 'forward' ? '' : singlePost(post).text ?? ''
  const text = request?.operation === 'forward' ? '[转发]' : [
    op.action === 'replyImage' && '[图片]',
    op.action === 'channelChat' && op.request.mention && '@' + op.request.mention,
    written,
    request && 'face' in request && request.face != null && '[表情 ' + request.face + ']',
    request && 'media' in request && request.media && '[' + request.media + ']'
  ].filter(Boolean).join(' ')
  return { room: channelTopic(account, message), person: direct ? personKey(channelPersonId(account, message)) : undefined,
    channel: [provider, appId, kind, id], text, written }
}

export function sentReceipt(target: ReturnType<typeof destination>, result: unknown, at = Date.now()): Receipt | undefined {
  if (!target || !result || typeof result !== 'object' || 'error' in result) return
  const { room, text, channel, person } = target
  if (!channel) {
    if (!('groupId' in result) || result.groupId !== room || !('seq' in result) || typeof result.seq !== 'number') return
    return { id: `group:${room}:${result.seq}`, room, at, text }
  }
  if (!('messageId' in result) || typeof result.messageId !== 'string' || !result.messageId) return
  return { id: JSON.stringify([...channel, result.messageId]), room, person, text, at, messageId: result.messageId,
    ...('refIdx' in result && typeof result.refIdx === 'string' && { refIdx: result.refIdx }) }
}

export function audience(turn: GroupTurn | undefined): Speaker[] {
  if (!turn) return [{ person: 'user', replyId: '' }]
  const { messages, group, externalChannel, reading } = turn
  const start = messages.findLastIndex(startsTurn)
  if (start < 0) return []
  const room = group.id
  const batch = new Set(turn.channelBatch ?? [messages[start]!.seq])
  const rows = externalChannel ? [...messages, ...(reading?.updates ?? [])] : messages.slice(start)
  return rows.flatMap(({ personId, botId, seq, time: at, notice, quote }) => {
    if (notice || botId === turn.member.botId) return []
    if (externalChannel && (!batch.has(seq) || !personId || botId)) return []
    const profileId = externalChannel ? personId! : botId ? `bot:${botId}` : 'user'
    const person = personKey(profileId)
    const quoteId = externalChannel ? turn.channelMessages?.find(m => m.seq === seq)?.quoteId
      : quote && `group:${room}:${quote.seq}`
    return [{ person, ...(profileId !== person && { profileId }), ...(quoteId && { quoteId }), replyId: `group:${room}:${seq}`, room, seq, at }]
  })
}
