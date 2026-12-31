import type { BotChannel, BotTurnEntry } from '../../../shared/bots'
import type { reflectionState } from '../evolution/state'
import type { BotTurn } from '../runtime/turn'

type Report = (error: unknown) => Promise<void>

export async function observePrivateTurn(state: Pick<ReturnType<typeof reflectionState>, 'record' | 'recordTools'>,
  users: readonly BotTurnEntry[], round: BotTurn, toolSucceeded: boolean, report: Report, expressed?: string, names: readonly string[] = [],
  work?: ReturnType<BotTurn['takeWork']>) {
  // Intersect the original waits with each input's ownership interval in applyWork.
  let start = work?.start
  for (const [i, row] of users.entries()) {
    const end = round.privateCuts[i] ?? (i === users.length - 1 ? work?.end : undefined)
    const slice = work && start !== undefined && end !== undefined ? { ...work, start, end } : undefined
    if (slice) start = slice.end
    await state.record('chat', { input: round.privatePsyche[i], speakers: [{ person: 'user', replyId: row.id, at: row.time }],
      privateText: row.text, work: slice,
      expressed: i === users.length - 1 && i === round.privatePsyche.length - 1 ? expressed : undefined }).catch(report)
  }
  if (toolSucceeded) await state.recordTools(names,
    users.length === round.privatePsyche.length ? round.privatePsyche.at(-1)?.fulfill : undefined).catch(report)
}

// Each steered input owns the proposals and visible peers from its own decision.
export async function commitPrivateContacts(call: BotChannel, users: readonly BotTurnEntry[], round: BotTurn, report: Report) {
  const updates = [...round.earlierContacts, { update: round.contacts, linkPeers: round.linkPeers }]
  for (const [i, entry] of users.entries()) {
    const observation = updates[i]
    if (!observation) continue
    const { update = {}, linkPeers } = observation
    await call({ action: 'people', update, source: { turn: entry.id, ...(linkPeers.length && { linkPeers }) } }).catch(report)
  }
}
