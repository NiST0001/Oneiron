import type { BotOperation } from '../../../shared/bots'
import { qqBridge } from '../../../shared/desktop-protocol/bot-channels'
import { channelPersonId, channelTopic } from '../channels/identity'
import { singlePost } from '../channels/replies'
import type { GroupTurn } from '../groups'
import { startsTurn } from '../groups/context'

export interface Receipt { id: string; person?: string; room?: string; at: number; text: string }
interface Speaker { person: string; replyId: string; room?: string; seq?: number; at?: number }

// Learning aliases only. Tool access always uses the original channel identities.
function personKey(id: string, owners?: string) {
  const [, provider, , sender] = id.split(':')
  const qq = qqBridge(provider) && sender && /^[1-9]\d*$/.test(sender) ? sender : undefined
  const ids = new Set(owners?.split(/[\s,，;；、]+/).filter(Boolean))
  if (ids.size === 1 && ids.has(qq ?? id)) return 'user'
  return qq ? `qq:${qq}` : id
}

export function sentReceipt(op: BotOperation, result: unknown, owners?: string, at = Date.now()): Receipt | undefined {
  if (!result || typeof result !== 'object' || 'error' in result) return
  if (op.action === 'group' && !op.turnId && op.request.operation === 'send') {
    const { groupId: room, text, images } = op.request
    if (!('groupId' in result) || result.groupId !== room || !('seq' in result) || typeof result.seq !== 'number') return
    return { id: `group:${room}:${result.seq}`, room, at, text: text?.trim() || (images?.length ? '[图片]' : '') }
  }
  if (op.action !== 'napcat' || op.request.operation !== 'send' || !('messageId' in result) ||
      typeof result.messageId !== 'string' || !result.messageId) return
  const { provider = 'napcat', appId, kind, id, text, face, media } = singlePost(op.request)
  const account = { provider, appId }
  const target = kind === 'group'
    ? { room: channelTopic(account, { kind, conversation: id, sender: '' }) }
    : { person: personKey(channelPersonId(account, { kind: 'direct', conversation: id, sender: id }), owners) }
  return { id: JSON.stringify([provider, appId, kind, id, result.messageId]), ...target, at,
    text: [text, face != null && `[表情 ${face}]`, media && `[${media}]`].filter(Boolean).join(' ') }
}

export function audience(turn: GroupTurn | undefined, owners?: string): Speaker[] {
  if (!turn) return [{ person: 'user', replyId: '' }]
  const { messages, group, externalChannel, reading } = turn
  const start = messages.findLastIndex(startsTurn)
  if (start < 0) return []
  const room = externalChannel && !turn.channelRoom ? undefined : group.id
  const batch = new Set(turn.channelBatch ?? [messages[start]!.seq])
  const rows = externalChannel ? [...messages, ...(reading?.updates ?? [])] : messages.slice(start)
  return rows.flatMap(({ personId, botId, seq, time: at, notice }) => {
    if (notice || botId === turn.member.botId) return []
    if (externalChannel && (!batch.has(seq) || !personId || botId)) return []
    const person = externalChannel ? personKey(personId!, owners) : botId ? `bot:${botId}` : 'user'
    return [{ person, replyId: `group:${group.id}:${seq}`, room, seq, at }]
  })
}
