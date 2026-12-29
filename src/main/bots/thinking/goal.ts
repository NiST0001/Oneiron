import type { WakePlan } from '../../../shared/bots'

type Step = Pick<WakePlan, 'id' | 'previousId'>
export interface WakeResult { assessment?: unknown; id: string; status: string; nextStep?: string; at?: number; summary?: string }
export interface GoalState {
  scheduled?: string
  outcome?: string
  progress?: { planId: string; at: number; summary: string; status: string }
}

// A manual retry starts a new step. Editing an ordinary deadline keeps its lineage.
export function goalStep(id: string, prior?: WakePlan, continuing?: string): Step {
  const previousId = prior?.interrupted ? prior.id : continuing ?? prior?.previousId
  return previousId ? { id, previousId } : { id }
}

// Use the saved links for both tool receipts and recovery after a restart.
export function nextStep(plans: readonly Step[], id: string, preferred?: string) {
  let first: string | undefined
  for (const plan of plans) {
    if (plan.previousId !== id) continue
    if (!preferred || plan.id === preferred) return plan.id
    first ??= plan.id
  }
  return first
}

export function advanceGoal(goal: GoalState, wake: WakeResult) {
  goal.scheduled = wake.nextStep ?? (wake.status === 'completed' ? undefined : wake.id)
  goal.outcome = wake.status
  if (wake.at !== undefined && wake.summary) {
    goal.progress = { planId: wake.id, at: wake.at, summary: wake.summary, status: wake.status }
  }
}
