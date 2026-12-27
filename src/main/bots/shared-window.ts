import type { SessionEntry, ContextEvent } from '@earendil-works/pi-coding-agent'
import type { BotSettings, GroupHistory } from '../../shared/bots'
import { dialogueEntry } from './dialogue'
import { windowStart } from './context'
import { messageText, startsTurn, type groupContext } from './groups/context'
import type { GroupTurn } from './groups'

export type WindowMessage = ContextEvent['messages'][number]
type Context = Awaited<ReturnType<typeof groupContext>>
export type CurrentTopic = { turn: GroupTurn; context: Context }
type Line = Context['recent'][number] & { source?: string; groupId?: string }
type Topic = { key: string; lines: Line[]; message: WindowMessage }
type Slot = { time: number; index?: number; topic?: Topic; message: WindowMessage }

function topic(id: string, seq: number, lines: Line[], images: Context['images'] = []): Topic {
  const text = lines.map(m => m.name + ': ' + m.text).join('\n')
  return { key: `group:${id}:${seq}`, lines, message: { role: 'user', timestamp: lines[0]!.time,
    content: [{ type: 'text', text }, ...images] } }
}

// Keep the SDK branch intact. A whole group topic occupies one user slot,
// including subsequent speakers and review rounds, regardless of message count.
export function sharedWindow(branch: SessionEntry[], from: number, afterTime: number, settings: BotSettings,
  history: GroupHistory[], botId: string, incoming?: WindowMessage, current?: CurrentTopic) {
  const slots: Slot[] = []
  // The journal keys shared topics by [provider, appId, kind, room, sender].
  // The live group transcript replaces every sender's slice of this room.
  const room = current?.turn.channelRoom
  const roomPrefix = room && JSON.stringify([room.provider, room.appId, 'group', room.room]).slice(0, -1) + ','
  for (const { id, name, source, messages } of history) {
    if (roomPrefix && id.startsWith(roomPrefix)) continue
    const first = messages[0]!
    if (first.time <= afterTime) continue
    // A manually resumed direct message can predate later replies in the same journal.
    if (current?.turn.externalChannel && !room && id === current.turn.group.id && first.seq >= current.context.user.seq) continue
    const lines = messages.map(m => ({ source: source ?? '群聊：' + name, groupId: id,
      id: m.botId ? m.botId === botId ? 'self' : 'bot:' + m.botId : 'user',
      name: m.name || '用户', text: messageText(m, false), time: m.time }))
    const item = topic(id, first.seq, lines)
    slots.push({ time: first.time, message: item.message, topic: item })
  }
  if (current) {
    const { turn, context } = current
    const { recent, currentIndex } = context
    // Direct channel conversations already have their history in the journal.
    for (let i = turn.externalChannel && !room ? currentIndex : 0; i < currentIndex;) {
      const start = i++
      while (i < currentIndex && !startsTurn(turn.messages[i]!)) i++
      const first = turn.messages[start]!
      if (first.time <= afterTime) continue
      const item = topic(turn.group.id, first.seq, recent.slice(start, i))
      slots.push({ time: first.time, message: item.message, topic: item })
    }
    incoming = topic(turn.group.id, context.user.seq, recent.slice(currentIndex), context.images).message
  }
  // Merge by turn start, preserving SDK ordering even for tool messages.
  let time = 0, start = branch.length, count = 0
  while (start > from && count < settings.contextTurns) {
    const entry = branch[--start]!
    if (entry.type === 'message' && entry.message.role === 'user') count++
  }
  for (let index = start; index < branch.length; index++) {
    const entry = branch[index]!
    if (entry.type !== 'message') continue
    if (entry.message.role === 'user') time = entry.message.timestamp
    slots.push({ time, index, message: entry.message })
  }
  slots.sort((a, b) => a.time - b.time)
  const selected = slots.slice(windowStart(slots, slot => slot.message, settings, incoming))
  const recent: Line[] = [], groups: Line[] = [], keys: string[] = []
  let first = branch.length, privateTurns = 0
  for (const slot of selected) {
    if (slot.topic) {
      groups.push(...slot.topic.lines)
      recent.push(...slot.topic.lines)
      keys.push(slot.topic.key)
    } else {
      first = Math.min(first, slot.index!)
      const entry = dialogueEntry(branch[slot.index!]!)
      if (!entry) continue
      if (entry.role === 'user') privateTurns++
      recent.push({ id: entry.role === 'user' ? 'user' : 'self', name: entry.role === 'user' ? '用户' : '自己',
        source: '私聊', time: slot.message.timestamp, text: entry.text })
    }
  }
  if (current) keys.push(current.context.sourceId)
  return { first, privateTurns, recent, groups, keys }
}
