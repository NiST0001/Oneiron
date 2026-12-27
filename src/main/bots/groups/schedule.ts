import type { Group, GroupMember, GroupTurn, Message } from '../groups'
import { mentions } from './mentions'

type Phase = GroupTurn['phase']
export type Targets = GroupMember[] | { direct: GroupMember[] }
type RunBatch = (batch: GroupMember[], phase: Phase, round: number, invited: boolean) => Promise<{ text: string; continueDiscussion?: boolean }[]>

/** Only public replies can hand off work. Refresh eligibility between batches. */
export async function scheduleDiscussion(group: Group, targets: Targets, retry: Message | undefined,
  eligible: () => GroupMember[], runBatch: RunBatch) {
  const { members, parallel = 1, rounds = 1 } = group

  const requests = new Set<GroupMember>()
  async function schedule(queue: GroupMember[], phase: Phase, round = 1) {
    const remaining = new Set(queue)
    const priority = new Set<GroupMember>()
    function invite(named: GroupMember[]) {
      for (const member of named) if (remaining.delete(member)) priority.add(member)
    }
    if (phase === 'discuss' && round === 1 && Array.isArray(targets)) invite(targets)
    while (priority.size || remaining.size) {
      const active = eligible()
      if (!active.length) break
      const batch: GroupMember[] = []
      // Other members need the named speakers' replies before they can take over.
      const invited = priority.size > 0
      const pending = invited ? priority : remaining
      for (const member of pending) {
        pending.delete(member)
        if (active.includes(member)) batch.push(member)
        if (batch.length === parallel) break
      }
      if (!batch.length) continue
      const replies = await runBatch(batch, phase, round, invited || !!retry?.retry?.invited)
      if (phase === 'assign') return replies[0]?.text ?? ''
      if (phase !== 'discuss') continue
      replies.forEach((reply, i) => {
        if (reply.text && reply.continueDiscussion) requests.add(batch[i]!)
      })
      for (const { text } of replies) {
        if (remaining.size && /[@＠]/.test(text)) invite(mentions(text, members))
      }
    }
    return ''
  }

  if (retry?.retry) {
    await schedule(members.filter(m => m.botId === retry.botId), retry.retry.phase, retry.round)
  } else if (!Array.isArray(targets)) {
    await schedule(targets.direct, 'direct')
  } else if (targets.length && group.mode !== 'free') {
    await schedule(targets, 'direct')
  } else if (group.mode === 'host') {
    const host = members.find(m => m.botId === group.host)!
    const assignments = mentions(await schedule([host], 'assign'), eligible()).filter(m => m !== host)
    if (assignments.length) {
      await schedule(assignments, 'work')
      await schedule([host], 'summary')
    }
  } else if (group.mode === 'free') {
    for (let round = 1; (rounds === 0 || round <= rounds) && eligible().length; round++) {
      requests.clear()
      await schedule(eligible(), 'discuss', round)
      if (!eligible().some(member => requests.has(member))) break
    }
  }
}
