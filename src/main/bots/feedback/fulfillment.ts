import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { advanceNeeds, satisfyNeeds, type Need } from '../autonomy/needs'
import { consumeEvents } from '../autonomy/events'
import { reviewCues } from '../autonomy/cues'
import { reviewGoal } from '../autonomy/goal-schedule'
import type { Rhythm } from '../evolution/rhythm'
import type { Psyche } from '../thinking/psyche'
import type { LongGoal } from '../thinking/long-term'
import type { Receipt } from './audience'
import { express } from '../evolution/feelings'
import { rewardProgress } from '../evolution/affect'
import { contact } from '../thinking/psyche'

export interface Review {
  observed: Rhythm
  seen: Parameters<typeof reviewCues>[1]
  goal?: LongGoal
  revision?: unknown
  planId?: string
}

// A review acknowledges only the observed occurrences. It never proves an action.
export function advanceMotives(previous: Rhythm | undefined, rhythm: Rhythm, review?: Review) {
  advanceNeeds(previous, rhythm, !!review, review?.observed.at)
  if (!review) return
  reviewCues(rhythm, review.seen)
  consumeEvents(rhythm, review.observed)
  reviewGoal(rhythm, review.goal, review.revision, rhythm.at, review.planId)
}

export interface Fulfillment { curiosity?: string; focus?: string; sharing?: string }
export const fulfillmentPrompt = '一次行动可兼顾多项需求。可在 psyche.fulfill 中用 curiosity、focus 分别填写实际打算用于探索或深入工作的工具名，sharing 填准备公开分享的具体原话，公开短句和工具意图也写入行动方案。仅填有关项，安排计划或静默时省略，实际结果由系统核对。'

interface Evidence {
  input?: Psyche
  sent?: Receipt[]
  expressed?: string
  succeeded?: readonly string[]
  achieved?: boolean
}

// Only the host supplies evidence. The decision can name a tool or a phrase,
// never mark its own intention as accomplished.
export function settleMotives(rhythm: Rhythm, { input, sent, expressed, succeeded, achieved }: Evidence,
  mind: { mood: boolean; people: boolean }) {
  const fulfilled = new Set<Need>()
  const proposal = input?.fulfill
  for (const axis of ['curiosity', 'focus'] as const) {
    const tool = proposal?.[axis]
    if (tool && tool !== ONEIRON_TOOLS.wakeup && succeeded?.includes(tool)) fulfilled.add(axis)
  }
  if (achieved) {
    fulfilled.add('satisfaction')
    if (rhythm.affect) rewardProgress(rhythm.affect)
  }
  const phrase = typeof proposal?.sharing === 'string' && proposal.sharing.trim()
  let eased = false
  function delivered(text: string, row?: NonNullable<Rhythm['receipts']>[number]) {
    if (!text.trim()) return
    fulfilled.add('social')
    if (phrase && text.includes(phrase)) fulfilled.add('sharing')
    if (mind.mood && input?.release && !eased) {
      const relief = express(rhythm, rhythm.at, input.release, input.disclosure, text)
      if (row && relief) row.relief = relief
      eased = !!relief
    }
  }
  for (const { written, ...receipt } of sent ?? []) {
    const row = contact(rhythm, receipt, input?.contact, mind.people)
    if (row) delivered(written ?? receipt.text, row)
  }
  if (expressed) delivered(expressed)
  if (fulfilled.size) satisfyNeeds(rhythm, [...fulfilled])
}
