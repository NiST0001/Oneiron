import type { BotChannel, BotTurnEntry } from '../../../shared/bots'
import type { reflectionState } from '../evolution/state'
import type { BotTurn } from '../runtime/turn'

type Report = (error: unknown) => Promise<void>

export async function observePrivateTurn(state: Pick<ReturnType<typeof reflectionState>, 'observe' | 'recordTools'>,
  users: readonly BotTurnEntry[], round: BotTurn, toolSucceeded: boolean, report: Report, expressed?: string, names: readonly string[] = [],
  work?: ReturnType<BotTurn['takeWork']>) {
  for (const [i, row] of users.entries()) {
    await state.observe('chat', round.privatePsyche[i], [{ person: 'user', replyId: row.id, at: row.time }], [], undefined, row.text,
      i === users.length - 1 && i === round.privatePsyche.length - 1 ? expressed : undefined,
      i === users.length - 1 ? work : undefined).catch(report)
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
