import { randomUUID } from 'node:crypto'
import type { Bot } from '../../../shared/bots'
import type { Speaker } from '../../../shared/desktop-protocol/bot-groups'
import type { Group, GroupMember, GroupProgress, GroupRunner, GroupTurn, Message } from '../groups'
import { prepareMessages, recentMessages, startsTurn } from './context'
import { scheduleDiscussion, type Targets } from './schedule'
import type { GroupStore } from './store'
import { pauseReply, replyLines } from '../channels/replies'
import { appendProgress } from './stream'

type Reply = Awaited<ReturnType<GroupRunner>> & { settle?: (sent: string) => ReturnType<GroupRunner> }
type BatchHistory = { rows: Promise<Message[]>; windows: Map<string, Message[]> }

/** Only removals take effect mid-turn. Rejoining never revives an old assignment. */
export function startDiscussion(group: Group, targets: Targets, store: Pick<GroupStore, 'recent' | 'append' | 'usage'>,
  open: (id: string) => Promise<Bot>, replyTo: GroupRunner, changed: (botId?: string, event?: GroupProgress) => void = () => {}, retry?: Message, userSeq?: number) {
  const { id, members, budget = 0 } = group
  const original = retry?.retry
  const through = original?.through ?? retry?.seq
  userSeq = original?.userSeq ?? userSeq
  const controller = new AbortController()
  // Keep batch order until commit. Only unfinished slots own cancellation and approvals.
  const visible = new Map<string, { cancel?: AbortController; speaker: Speaker; turn?: GroupTurn }>()
  let roster = members
  function cancelExcept(ids?: Set<string>) {
    for (const [botId, entry] of visible) {
      if (!entry.cancel || ids?.has(botId)) continue
      visible.delete(botId)
      entry.cancel.abort()
    }
    changed()
  }
  controller.signal.addEventListener('abort', () => cancelExcept())
  function retainMembers(ids: Set<string>) {
    roster = roster.filter(m => ids.has(m.botId))
    cancelExcept(ids)
  }

  async function speak(member: GroupMember, phase: GroupTurn['phase'], round: number,
    opened: PromiseSettledResult<Bot>, history: BatchHistory, invited: boolean): Promise<Reply> {
    const { botId } = member
    const entry = visible.get(botId)
    if (!entry?.cancel) return { text: '' }
    const { speaker, cancel } = entry
    const { signal } = cancel
    let reply: Reply
    try {
      if (opened.status === 'rejected') throw opened.reason
      const bot = opened.value
      const rows = await history.rows
      if (signal.aborted) return { text: '' }
      const key = `${bot.settings.contextTurns}:${bot.settings.contextTokens}`
      let messages = history.windows.get(key)
      if (!messages) {
        messages = recentMessages(rows, bot.settings)
        history.windows.set(key, messages)
      }
      if (bot.sessionPath) {
        speaker.cwd = bot.cwd
        speaker.sessionPath = bot.sessionPath
        changed()
      }
      const turn = { id: randomUUID(), group: { ...group, members: roster }, member, phase, round, messages, invited }
      entry.turn = turn
      reply = await replyTo(bot, turn, signal, event => {
        if (visible.get(botId)?.cancel !== cancel) return
        appendProgress(speaker, event)
        changed(botId, event)
      })
      const memory = reply.channelMemory
      if (memory) reply.settle = sent => replyTo(bot, { ...turn, delivery: { memory, sent } }, signal)
    } catch (error) {
      const usage = (error as Pick<Reply, 'usage'> | null)?.usage
      reply = { text: '', usage, error: error instanceof Error ? error.message : String(error) }
    }
    if (signal.aborted) return { text: '', usage: reply.usage }
    if (reply.text) {
      const lines = replyLines(reply.text)
      visible.set(botId, { cancel: lines.length > 1 ? cancel : undefined,
        speaker: { botId, cwd: speaker.cwd, text: lines[0]?.text, stage: 'done' } })
    } else visible.delete(botId)
    changed()
    return reply
  }

  async function openBatch(batch: GroupMember[]) {
    for (const { botId } of batch) visible.set(botId, { speaker: { botId }, cancel: new AbortController() })
    changed()
    return Promise.allSettled(batch.map(async ({ botId }) => {
      const bot = await open(botId)
      if (bot.status !== 'active') throw new Error('智能体已归档')
      return bot
    }))
  }

  function batchRows(turns: number) {
    const rows = store.recent(id, turns, through)
    // Older retry notices could be written after a newer user message.
    if (original && original.through === undefined && rows.findLast(startsTurn)?.seq !== original.userSeq) {
      return store.recent(id, turns, original.userSeq)
    }
    return rows
  }

  async function run() {
    if (!members.length) return
    let spent = budget ? store.usage().cost(id) : 0
    let limited = false
    let prepared: Message | undefined
    async function historyFor(rows: Message[]) {
      const index = rows.findLastIndex(row => row.seq === userSeq)
      if (index < 0) return rows
      if (prepared) {
        rows[index] = prepared
        return rows
      }
      const result = await prepareMessages(rows)
      prepared = result[index]
      return result
    }

    async function runBatch(batch: GroupMember[], phase: GroupTurn['phase'], round: number, invited: boolean) {
      if (budget > 0 && spent >= budget) {
        limited = true
        store.append(id, '群聊费用已达到预算，已停止安排后续发言。', undefined, true)
        changed()
        return []
      }
      const opened = await openBatch(batch)
      if (!visible.size) return []
      let turns = 0
      for (const result of opened) {
        if (result.status === 'fulfilled' && visible.has(result.value.botId)) {
          turns = Math.max(turns, result.value.settings.contextTurns)
        }
      }
      const rows = !turns && userSeq !== undefined ? [] : batchRows(turns || 1)
      userSeq ??= rows.findLast(startsTurn)!.seq
      // Keep the original snapshot boundary even when a retry fails on a later topic.
      const assignment = { phase, userSeq, ...(invited && { invited }), through: rows.at(-1)?.seq ?? through }
      const history: BatchHistory = { rows: turns ? historyFor(rows) : Promise.resolve(rows), windows: new Map() }
      const replies = await Promise.all(batch.map((m, i) => speak(m, phase, round, opened[i]!, history, invited)))
      for (const [index, reply] of replies.entries()) {
        const member = batch[index]!
        const record = (usage: Reply['usage']) => {
          if (!usage) return
          store.usage().record(id, userSeq!, round, member.botId, usage)
          spent += usage.cost ?? 0
        }
        record(reply.usage)
        if (reply.error !== undefined) store.append(id, reply.error, member, true, { round, retry: assignment })
        if (reply.text) {
          const entry = visible.get(member.botId)
          const sent: string[] = []
          for (const line of replyLines(reply.text)) {
            if (!entry) break
            if (line.pause && entry.cancel) await pauseReply(line.pause, entry.cancel.signal).catch(() => {})
            if (entry.cancel?.signal.aborted) break
            store.append(id, line.text, member, false, { round, cwd: entry.speaker.cwd })
            sent.push(line.text)
            if (entry.cancel) {
              entry.speaker.text = ''
              changed()
            }
          }
          reply.text = sent.join('\n')
          if (reply.settle && reply.text && !entry?.cancel?.signal.aborted) {
            try {
              const receipt = await reply.settle(reply.text)
              record(receipt.usage)
              reply.warning ||= receipt.error
            } catch (error) {
              if (!entry?.cancel?.signal.aborted) reply.warning ||= String(error)
            }
          }
          visible.delete(member.botId)
        }
        if (reply.warning) store.append(id, reply.warning, member, true)
      }
      visible.clear()
      changed()
      return replies
    }

    await scheduleDiscussion(group, targets, retry, () => controller.signal.aborted || limited ? [] : roster, runBatch)
  }

  return { controller, retainMembers, mode: group.mode,
    activeTurn(botId: string, turnId: string) {
      const entry = visible.get(botId)
      if (entry?.turn?.id === turnId && !entry.cancel?.signal.aborted) return entry.turn
    },
    get speaking() { return Array.from(visible.values()).filter(entry => entry.cancel).map(entry => entry.speaker.botId) },
    get speakers(): readonly Speaker[] { return Array.from(visible.values(), entry => ({ ...entry.speaker })) },
    done: run() }
}
