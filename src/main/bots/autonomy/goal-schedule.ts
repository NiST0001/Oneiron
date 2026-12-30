import type { LongGoal, LongTermState } from '../thinking/long-term'
import { reviseGoal } from '../evolution/goals'
import type { Cue } from './cues'
import { compareDeadline, isDue } from './deadline'

export function awaitingReview(goal: LongGoal) {
  return goal.status === 'active' && !goal.scheduled
}

// A review deadline brings a thought forward; the decision chooses when to act.
export function goalCues(state: LongTermState): Cue[] {
  return (state.goals ?? []).filter(awaitingReview).map<Cue>(goal => ({
    kind: 'goal', key: goal.id, label: `目标复查：${goal.intent}`, at: goal.reviewAt,
    strength: goal.priority * 20, priority: goal.priority
  }))
}

export function dueGoal(state: LongTermState, now: number) {
  const due = goalCues(state).filter(cue => isDue(cue.at, now)).sort(compareDeadline)[0]
  return due && state.goals?.find(goal => goal.id === due.key)
}

export const reviewPrompt = 'dueGoal 是本次到期目标。先看当前阶段和上次差距，再决定继续、修订或暂停。推进时在 activity 中附 goalId:dueGoal.id，intent 写明本阶段的具体行动，speak 填 false。按本轮可用的活动方式选择时机，修订与推进分开进行。已有排期的目标等待原计划，普通活动省略 goalId。'

export function goalActivity(due: LongGoal | undefined, goalId: string | undefined, revision: unknown) {
  return goalId === undefined || (!!due && goalId === due.id && !revision)
}

export function reviewGoal(state: LongTermState, due: LongGoal | undefined, revision: unknown, at: number, planId?: string) {
  const current = due && state.goals?.find(goal => goal.id === due.id)
  if (current && current.status === 'active' && !current.scheduled && current.updatedAt === due?.updatedAt) {
    current.reviewAt = at + current.reviewSeconds * 1000
    current.updatedAt = at
    if (planId) current.scheduled = planId
  }
  if (revision) reviseGoal(state, revision, at)
}
