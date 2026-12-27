import { mindOf, type Bot, type BotChannel, type BotTurnEntry, type PeopleUpdate } from '../../../shared/bots'
import { recentLinkPeers } from '../cognition/people'
import type { GroupTurn } from '../groups'
import { CONTINUE, groupContext } from './context'
export type { GroupCommand, GroupReporter } from './activity'

type Context = Awaited<ReturnType<typeof groupContext>>
interface MemberRuntime {
  call: BotChannel
  history(context: Context): Promise<Context['recent']>
  prepare(context: Context): Promise<{ details: object; contacts?: PeopleUpdate; prompt?: string }>
  respond(label: string, prompt: string, payload: object, project: (raw: string) => string, images?: Context['images']): Promise<string>
  remember(entries: BotTurnEntry[]): Promise<void>
}

// Only the public answer leaves the member runtime. Memory and relationship
// updates use the same group evidence, independently of the private SDK branch.
export async function runGroupTurn(turn: GroupTurn, bot: Bot, signal: AbortSignal, runtime: MemberRuntime) {
  const context = await groupContext(turn)
  signal.throwIfAborted()
  const { user, currentIndex, room, system, sourceId } = context
  const batch = new Set(turn.channelBatch ?? [user.seq])
  const speakers = turn.externalChannel ? turn.messages.flatMap((message, i) => {
    const line = context.recent[i]!
    return message.personId && batch.has(message.seq) ? [{ ...line }] : []
  }) : []
  const prior = await runtime.history(context)
  signal.throwIfAborted()
  const recent = [...prior, ...context.recent.slice(currentIndex)]
  // Keep the user's place before any member replies. All stages share one
  // projection; the full message, quote and references travel in `user`.
  const recentDialogue = recent.with(prior.length, { ...recent[prior.length]!, text: '（本轮原文见顶层 user 字段）' })
  const { details, contacts, prompt } = await runtime.prepare({ ...context, recent: recentDialogue })
  signal.throwIfAborted()
  const label = [room.name, turn.messages[currentIndex]!.text].filter(Boolean).join(' · ')
  // The action system prompt already carries the phase and this member's duty.
  const roster = room.roster.map(m => m.id === 'self' ? { ...m, duty: undefined } : m)
  let continueDiscussion = false
  const text = await runtime.respond(label, [prompt, system].filter(Boolean).join('\n'),
    { room: { name: room.name, announcement: room.announcement, roster, speaker: room.speaker }, recentDialogue, user: user.text, ...details },
    raw => {
      const answer = raw.trim()
      if (turn.externalChannel && answer === '[[PASS]]') return ''
      if (turn.phase !== 'discuss') return answer
      continueDiscussion = answer.startsWith(CONTINUE)
      return answer === '[[PASS]]' ? '' : continueDiscussion ? answer.slice(CONTINUE.length).trimStart() : answer
    }, context.images)
  signal.throwIfAborted()
  if (!text && !turn.externalChannel) return { text }

  const warnings: string[] = []
  const peers = turn.externalChannel ? [...new Set(speakers.map(m => m.id))]
    : room.roster.filter(m => m.id !== 'self').map(m => m.id)
  const mind = mindOf(bot.settings)
  const linkPeers = mind.network ? recentLinkPeers(recent).filter(id => !peers.includes(id)) : []
  const evidence = { peers, ...(linkPeers.length && { linkPeers }) }
  if (contacts && mind.people) {
    await runtime.call({ action: 'people', update: contacts, source: { turn: sourceId + ':' + turn.id, ...evidence } })
      .catch(error => warnings.push(String(error)))
  }
  if (!signal.aborted) {
    const input = turn.externalChannel ? [`【渠道：${room.name}】`,
      ...speakers.map(m => `${m.name} [${m.id}]：${m.text}`),
      (!speakers.length || user.text !== speakers.at(-1)?.text) && user.text].filter(Boolean)
      : context.recent.slice(currentIndex).map((m, i) => {
        const id = mind.people && m.id.startsWith('bot:') ? ` [${m.id}]` : ''
        return i ? `${m.name}${id}：${m.text}` : `【群聊：${room.name}】${id}${user.text}`
      })
    const entries: BotTurnEntry[] = [{ id: sourceId, parentId: null, role: 'user', text: input.join('\n'), ...evidence }]
    if (text) entries.push({ id: turn.id, parentId: sourceId, role: 'assistant', text })
    await runtime.remember(entries).catch(error => warnings.push(String(error)))
  }
  return { text, continueDiscussion, warning: warnings.join('\n') }
}
