import { randomUUID } from 'node:crypto'
import type { Bot } from '../../../shared/bots'
import type { Group, GroupMember, GroupRunner, GroupTurn } from '../groups'
import { recentMessages } from './context'
import { mentions } from './mentions'
import type { GroupStore } from './store'

/** Only removals take effect mid-turn. Rejoining never revives an old assignment. */
export function startDiscussion(group: Group, targets: GroupMember[], store: GroupStore,
  open: (id: string) => Promise<Bot>, replyTo: GroupRunner) {
  const { id, members } = group
  const controller = new AbortController()
  let roster = members
  let speaker = ''
  let current: AbortController | undefined
  function retainMembers(ids: Set<string>) {
    roster = roster.filter(m => ids.has(m.botId))
    if (!ids.has(speaker)) current?.abort()
  }

  const speak = async (member: GroupMember, phase: GroupTurn['phase']) => {
    if (controller.signal.aborted || !roster.includes(member)) return ''
    speaker = member.botId
    current = new AbortController()
    const signal = AbortSignal.any([controller.signal, current.signal])
    let reply: Awaited<ReturnType<GroupRunner>>
    try {
      const bot = await open(member.botId)
      if (signal.aborted) return ''
      if (bot.status !== 'active') throw new Error('智能体已归档')
      const messages = recentMessages(store.recent(id, bot.settings.contextTurns), bot.settings)
      reply = await replyTo(bot, { id: randomUUID(), group: { ...group, members: roster }, member, phase, messages }, signal)
      if (signal.aborted) return ''
    } catch (error) {
      if (!signal.aborted) store.append(id, error instanceof Error ? error.message : String(error), member, true)
      return ''
    }
    if (reply.text) store.append(id, reply.text, member)
    if (reply.warning) store.append(id, reply.warning, member, true)
    return reply.text
  }

  async function run() {
    if (targets.length) {
      for (const member of targets) await speak(member, 'direct')
    } else if (group.mode === 'host') {
      const host = members.find(m => m.botId === group.host)!
      const assignments = mentions(await speak(host, 'assign'), members).filter(m => m !== host)
      for (const member of assignments) await speak(member, 'work')
      if (assignments.length) await speak(host, 'summary')
    } else {
      // One opportunity each, with explicit handoffs moving the next speaker forward.
      let remaining = [...members]
      while (remaining.length && !controller.signal.aborted) {
        const member = remaining.shift()!
        const next = mentions(await speak(member, 'discuss'), remaining)
        remaining = [...next, ...remaining.filter(m => !next.includes(m))]
      }
    }
  }

  return { controller, retainMembers, mode: group.mode, get speaker() { return speaker }, done: run() }
}
