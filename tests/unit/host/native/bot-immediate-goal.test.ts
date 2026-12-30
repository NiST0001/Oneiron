import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { WakeTurn } from '../../../../src/main/bots/autonomy/wake'
import { reviseGoal, settleGoal } from '../../../../src/main/bots/evolution/goals'
import type { LongTermState } from '../../../../src/main/bots/thinking/long-term'

const proposal = { operation: 'create', intent: '整理资料', priority: 3, reviewSeconds: 60,
  stages: [{ title: '清点', criterion: '清单齐全' }, { title: '归档', criterion: '全部入库' }] }
const evidence = { summary: '已核实清单齐全', assessment: { met: true, evidence: '清单齐全' } }

it.each(['silent', 'later'] as const)('keeps execution evidence separate from a %s decision', decision => {
  const state: LongTermState = {}
  const goal = reviseGoal(state, proposal, 1)!
  goal.scheduled = 'original'
  const nextStep = decision === 'later' ? 'new' : undefined
  settleGoal(state, { id: 'original', decision, status: 'completed', nextStep, ...evidence }, 2)
  expect(goal.index).toBe(0)
  expect(goal.scheduled).toBe(nextStep)
  expect(goal.progress).toBeUndefined()
  expect(goal.assessment).toBeUndefined()
})

it('settles an immediate attempt only against its available goal and keeps gaps without a fictitious claim', () => {
  const state: LongTermState = {}
  const goal = reviseGoal(state, proposal, 1)!
  const other = reviseGoal(state, proposal, 1)!
  other.scheduled = 'now'
  const wake = { id: 'now', immediateGoalId: goal.id, status: 'completed', ...evidence }
  settleGoal(state, { ...wake, status: 'failed' }, 2)
  expect(goal).toMatchObject({ index: 0, outcome: 'failed' })
  expect(goal.scheduled).toBeUndefined()
  expect(other).toMatchObject({ scheduled: 'now', index: 0 })
  settleGoal(state, { ...wake, id: 'retry', summary: '仅找到部分清单' }, 3)
  expect(goal).toMatchObject({ index: 0, assessment: { met: false, gap: '完成条件待核实' } })
  goal.scheduled = 'pending'
  expect(settleGoal(state, wake, 4)).toBeUndefined()
  expect(goal.scheduled).toBe('pending')
  delete goal.scheduled
  goal.status = 'paused'
  expect(settleGoal(state, wake, 5)).toBeUndefined()
  expect(goal.index).toBe(0)
})

it('links only an explicit surviving continuation to an immediate action and advances on confirmed evidence', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-immediate-'))
  try {
    const state: LongTermState = {}
    const goal = reviseGoal(state, proposal, 1)!
    const record = { started: 1, scheduled: 1, intent: goal.intent, immediateGoalId: goal.id, ...evidence }
    const next = { id: 'next', at: 10, intent: '归档' }, other = { ...next, id: 'other' }
    const turn = new WakeTurn('now')
    turn.link({ plans: [next], changedId: next.id }, true)
    turn.link({ plans: [other, next], changedId: other.id })
    const result = turn.finish(home, record, 'completed', 'test')
    expect(result).toMatchObject({ immediateGoalId: goal.id, nextStep: next.id })
    settleGoal(state, result, 2)
    expect(goal).toMatchObject({ index: 1, scheduled: next.id, assessment: { met: true } })

    const cancelled = new WakeTurn('another')
    cancelled.link({ plans: [next, other], changedId: next.id }, true)
    cancelled.link({ plans: [other] })
    expect(cancelled.finish(home, record, 'completed', 'test').nextStep).toBeUndefined()
  } finally { await rm(home, { recursive: true, force: true }) }
})
