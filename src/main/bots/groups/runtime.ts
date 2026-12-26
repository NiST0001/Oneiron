import { mindOf, type Bot, type BotChannel, type BotTurnEntry, type PeopleUpdate } from '../../../shared/bots'
import type { GroupTurn } from '../groups'
import { groupContext } from './context'

type Context = ReturnType<typeof groupContext>
interface MemberRuntime {
  call: BotChannel
  prepare(context: Context): Promise<{ details: object; contacts?: PeopleUpdate; prompt?: string }>
  respond(label: string, prompt: string, payload: object, project: (raw: string) => string): Promise<string>
  remember(entries: BotTurnEntry[]): Promise<void>
}

// Only the public answer leaves the member runtime. Memory and relationship
// updates use the same group evidence, independently of the private SDK branch.
export async function runGroupTurn(turn: GroupTurn, bot: Bot, signal: AbortSignal, runtime: MemberRuntime) {
  const context = groupContext(turn)
  const { user, recent, room, system, sourceId } = context
  const { details, contacts, prompt } = await runtime.prepare(context)
  signal.throwIfAborted()
  const text = await runtime.respond(`${room.name} · ${user.text}`, [prompt, system].filter(Boolean).join('\n'),
    { room, recentDialogue: recent, user: user.text, projects: bot.projects, ...details },
    raw => turn.phase === 'discuss' && raw.trim() === '[[PASS]]' ? '' : raw.trim())
  if (!text) return { text }

  const warnings: string[] = []
  if (contacts && mindOf(bot.settings).people) {
    const peers = room.roster.filter(m => m.id !== 'self').map(m => m.id)
    await runtime.call({ action: 'people', update: contacts, source: { turn: sourceId + ':' + turn.id, peers } })
      .catch(error => warnings.push(String(error)))
  }
  if (!signal.aborted) {
    await runtime.remember([
      { id: sourceId, parentId: null, role: 'user', text: `【群聊：${room.name}】${user.text}` },
      { id: turn.id, parentId: sourceId, role: 'assistant', text }
    ]).catch(error => warnings.push(String(error)))
  }
  return { text, warning: warnings.join('\n') }
}
