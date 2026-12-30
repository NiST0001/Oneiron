import { randomUUID } from 'node:crypto'
import type { WakePlan } from '../../../shared/bots'
import { assessExecution } from '../feedback/deviation'
import { advanceGoal, nextStep, type WakeResult } from '../thinking/goal'
import type { GoalStage, LongGoal, LongTermState } from '../thinking/long-term'

function text(value: unknown) {
  return typeof value === 'string' ? value.trim() : ''
}

function stagesOf(input: unknown): GoalStage[] | undefined {
  if (!Array.isArray(input) || !input.length) return
  const stages: GoalStage[] = []
  for (const row of input) {
    const title = text(row?.title), criterion = text(row?.criterion), strategy = text(row?.strategy)
    if (!title || !criterion) return
    stages.push({ title, criterion, ...(strategy && { strategy }) })
  }
  return stages
}

export function reviseGoal(state: LongTermState, proposal: unknown, at: number): LongGoal | undefined {
  const input = (proposal ?? {}) as Record<string, unknown>
  const { operation, id } = input
  const goal = state.goals?.find(item => item.id === id)
  const reason = text(input.reason)
  if (operation !== 'create' && (!goal || !reason || goal.status === 'completed' || goal.status === 'abandoned')) return
  if (goal && (operation === 'pause' || operation === 'abandon')) {
    goal.status = operation === 'pause' ? 'paused' : 'abandoned'
    goal.reason = reason
    goal.updatedAt = at
    return goal
  }

  const priority = input.priority ?? goal?.priority, seconds = input.reviewSeconds ?? goal?.reviewSeconds
  if (typeof priority !== 'number' || !Number.isInteger(priority) || priority < 1 || priority > 5 ||
    typeof seconds !== 'number' || !Number.isSafeInteger(seconds) || seconds < 1) return
  const reviewAt = at + seconds * 1000
  const stages = stagesOf(input.stages)
  if (operation === 'create') {
    const intent = text(input.intent)
    if (id !== undefined || !intent || !stages) return
    const created: LongGoal = { id: randomUUID(), intent, priority, stages, index: 0, status: 'active',
      reviewSeconds: seconds, reviewAt, updatedAt: at }
    state.goals ??= []
    state.goals.push(created)
    return created
  }
  if (!goal || (operation !== 'revise' && operation !== 'resume')) return
  if (input.stages !== undefined && !stages) return
  if (operation === 'resume') {
    if (goal.status !== 'paused') return
    goal.status = 'active'
  }
  if (stages) goal.stages = [...goal.stages.slice(0, goal.index), ...stages]
  if (operation === 'resume' || input.reviewSeconds !== undefined) goal.reviewAt = reviewAt
  goal.reviewSeconds = seconds
  goal.priority = priority
  goal.reason = reason
  goal.updatedAt = at
  return goal
}

export function settleGoal(state: LongTermState, wake: WakeResult, at: number) {
  const goal = state.goals?.find(item => wake.immediateGoalId !== undefined
    ? item.id === wake.immediateGoalId && item.status === 'active' && !item.scheduled
    : item.scheduled === wake.id)
  if (!goal) return
  if (goal.status !== 'active') {
    if (wake.status === 'completed') delete goal.scheduled
    return
  }
  const stage = goal.stages[goal.index]!
  const summary = text(wake.summary)
  advanceGoal(goal, { ...wake, summary, at: wake.at ?? at })
  goal.updatedAt = at
  // Failed claims keep their plan; immediate turns only bind a real successor.
  if (wake.status !== 'completed') return goal
  goal.reviewAt = at + goal.reviewSeconds * 1000
  if (wake.decision === 'silent' || wake.decision === 'later') return goal
  goal.assessment = assessExecution(stage.criterion, summary, wake.assessment, stage.strategy)
  if (goal.assessment?.met) {
    stage.result = goal.assessment
    goal.index++
    if (goal.index === goal.stages.length) goal.status = 'completed'
  }
  return goal
}

export function reconcileGoals(state: LongTermState, plans: WakePlan[], at: number) {
  for (const goal of state.goals ?? []) {
    if (!goal.scheduled) continue
    const current = plans.find(plan => plan.id === goal.scheduled)
    const id = current?.id ?? nextStep(plans, goal.scheduled)
    const plan = current ?? plans.find(item => item.id === id)
    if (plan && goal.scheduled === plan.id && goal.reviewAt === plan.at) continue
    goal.scheduled = plan?.id
    goal.updatedAt = at
    if (plan) goal.reviewAt = plan.at
    else if (goal.status === 'active') {
      goal.status = 'paused'
      goal.reason = '复查计划已取消'
    }
  }
}
