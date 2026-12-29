import { expect, it } from 'vitest'
import { reconcileGoals, reviseGoal, settleGoal } from '../../../../src/main/bots/evolution/goals'
import type { LongTermState } from '../../../../src/main/bots/thinking/long-term'

const proposal = { operation: 'create', intent: '整理资料', priority: 3, reviewSeconds: 60,
  stages: [{ title: '清点', criterion: '清单齐全', strategy: '逐项核对' }, { title: '归档', criterion: '全部入库' }] }
const success = { status: 'completed', summary: '已核实清单齐全', assessment: { met: true, evidence: '清单齐全', effective: true } }

it('advances once per bound, evidenced wake and keeps accepted milestones across revisions', () => {
  const state: LongTermState = {}
  expect(reviseGoal(state, { ...proposal, stages: [{ title: '清点' }] }, 1)).toBeUndefined()
  const goal = reviseGoal(state, proposal, 1)!
  goal.scheduled = 'first'
  settleGoal(state, { id: 'first', status: 'completed', summary: '执行成功', nextStep: 'second' }, 2)
  expect(goal).toMatchObject({ index: 0, scheduled: 'second', assessment: { met: false } })
  settleGoal(state, { id: 'second', ...success, nextStep: 'third' }, 3)
  settleGoal(state, { id: 'second', ...success }, 4)
  expect(goal).toMatchObject({ index: 1, scheduled: 'third', assessment: { met: true, effective: true } })
  const stages = [{ title: '建索引', criterion: '可检索' }]
  reviseGoal(state, { id: goal.id, operation: 'revise', priority: 5, reason: '先支持查询', stages }, 5)
  expect(goal.stages).toMatchObject([{ ...proposal.stages[0], result: { met: true } }, stages[0]])
  settleGoal(state, { id: 'third', status: 'completed', summary: '已可检索', assessment: { met: true, evidence: '已可检索' } }, 6)
  expect(goal).toMatchObject({ priority: 5, index: 2, status: 'completed' })
  expect(reviseGoal(state, { id: goal.id, operation: 'resume', reason: '旧提议' }, 7)).toBeUndefined()
})

it('follows interrupted retries and manual deadlines, pauses on cancellation and keeps abandoned goals closed', () => {
  const state: LongTermState = {}
  const goal = reviseGoal(state, proposal, 1)!
  goal.scheduled = 'old'
  settleGoal(state, { ...success, id: 'old', status: 'failed' }, 2)
  const old = { id: 'old', at: 3, interrupted: true, intent: goal.intent }
  reconcileGoals(state, [old], 4)
  expect(goal).toMatchObject({ index: 0, scheduled: 'old', outcome: 'failed' })
  const retry = { id: 'retry', previousId: old.id, at: 7, intent: goal.intent }
  reconcileGoals(state, [retry], 5)
  reconcileGoals(state, [{ ...retry, at: 9 }], 6)
  expect(goal).toMatchObject({ scheduled: 'retry', reviewAt: 9 })
  reconcileGoals(state, [], 7)
  expect(goal.status).toBe('paused')
  expect(goal.scheduled).toBeUndefined()
  const edit = { id: goal.id, reason: '条件变化' }
  reviseGoal(state, { ...edit, operation: 'resume' }, 8)
  expect(goal).toMatchObject({ status: 'active', reviewAt: 60008 })
  reviseGoal(state, { ...edit, operation: 'abandon' }, 9)
  settleGoal(state, { ...success, id: 'retry' }, 10)
  expect(goal).toMatchObject({ status: 'abandoned', index: 0, reason: edit.reason })
})
