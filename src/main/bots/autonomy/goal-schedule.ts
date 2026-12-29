import type { LongGoal, LongTermState } from '../thinking/long-term'
import { reviseGoal } from '../evolution/goals'

// Piggyback on a scheduled thought. A review deadline alone never dispatches work.
export function dueGoal(state: LongTermState, now: number) {
  return state.goals?.filter(goal => goal.status === 'active' && !goal.scheduled && goal.reviewAt <= now)
    .sort((a, b) => b.priority - a.priority || a.reviewAt - b.reviewAt)[0]
}

export const reviewPrompt = 'dueGoal 是本次到期目标。先看当前阶段和上次差距，再决定继续、修订或暂停。推进时在 activity 中附 goalId:dueGoal.id，intent 写明本阶段的具体行动，speak 填 false。修订和排期分开进行。已有排期的目标等待原计划，普通活动省略 goalId。'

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
