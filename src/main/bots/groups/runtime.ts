import { mindOf, type Bot, type BotChannel, type BotTurnEntry, type PeopleUpdate } from '../../../shared/bots'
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
    { room: { name: room.name, announcement: room.announcement, roster }, recentDialogue, user: user.text, ...details },
    raw => {
      const answer = raw.trim()
      if (turn.phase !== 'discuss') return answer
      continueDiscussion = answer.startsWith(CONTINUE)
      return answer === '[[PASS]]' ? '' : continueDiscussion ? answer.slice(CONTINUE.length).trimStart() : answer
    }, context.images)
  signal.throwIfAborted()
  if (!text) return { text }

  const warnings: string[] = []
  if (contacts && mindOf(bot.settings).people) {
    const peers = room.roster.filter(m => m.id !== 'self').map(m => m.id)
    await runtime.call({ action: 'people', update: contacts, source: { turn: sourceId + ':' + turn.id, peers } })
      .catch(error => warnings.push(String(error)))
  }
  if (!signal.aborted) {
    await runtime.remember([
      { id: sourceId, parentId: null, role: 'user', text: [`【群聊：${room.name}】${user.text}`,
        ...context.recent.slice(currentIndex + 1).map(m => `${m.name}：${m.text}`)].join('\n') },
      { id: turn.id, parentId: sourceId, role: 'assistant', text }
    ]).catch(error => warnings.push(String(error)))
  }
  return { text, continueDiscussion, warning: warnings.join('\n') }
}
