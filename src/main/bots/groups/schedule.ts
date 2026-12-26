import type { Group, GroupMember, GroupTurn, Message } from '../groups'
import { mentions } from './mentions'

type Phase = GroupTurn['phase']
type RunBatch = (batch: GroupMember[], phase: Phase, round: number) => Promise<{ text: string; continueDiscussion?: boolean }[]>

/** Only public replies can hand off work. Refresh eligibility between batches. */
export async function scheduleDiscussion(group: Group, targets: GroupMember[], retry: Message | undefined,
  eligible: () => GroupMember[], runBatch: RunBatch) {
  const { members, parallel = 1, rounds = 1 } = group

  const requests = new Set<GroupMember>()
  async function schedule(queue: GroupMember[], phase: Phase, round = 1) {
    let remaining = [...queue]
    while (remaining.length) {
      const active = eligible()
      if (!active.length) break
      const batch: GroupMember[] = []
      while (remaining.length && batch.length < parallel) {
        const member = remaining.shift()!
        if (active.includes(member)) batch.push(member)
      }
      if (!batch.length) break
      const replies = await runBatch(batch, phase, round)
      if (phase === 'assign') return replies[0]?.text ?? ''
      if (phase !== 'discuss') continue
      replies.forEach((reply, i) => {
        if (reply.text && reply.continueDiscussion) requests.add(batch[i]!)
      })
      if (!remaining.length) continue
      const handoffs = new Set<GroupMember>()
      for (const { text } of replies) {
        if (/[@＠]/.test(text)) for (const next of mentions(text, remaining)) handoffs.add(next)
      }
      if (handoffs.size) remaining = [...handoffs, ...remaining.filter(m => !handoffs.has(m))]
    }
    return ''
  }

  if (retry?.retry) {
    await schedule(members.filter(m => m.botId === retry.botId), retry.retry.phase, retry.round)
  } else if (targets.length) {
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
