import { recover, type Rhythm } from '../evolution/rhythm'
import { fatiguePressure, type Affect } from '../evolution/affect'

const hour = 3_600_000
const reasons = {
  curiosity: '好奇心持续积累，想探索一个问题',
  social: '社交需求积累，想起近来的交往',
  sharing: '分享欲积累，想整理值得分享的发现',
  focus: '专注持续，想深入梳理一件事',
  satisfaction: '满足感持续偏低，想想哪里还欠一点'
}
export type Need = keyof typeof reasons
const axes = Object.keys(reasons) as Need[]
type Loads = Partial<Record<Need, number>>
export interface NeedState {
  needs?: Loads
  // Only reviewed axes have a separate clock. The underlying need remains intact.
  needReview?: Loads
}

// At rest the urge can build, but rest wins the decision.
function pressure(mind: Affect) {
  const { energy, curiosity, social, sharing, focus, satisfaction, fatigue } = mind
  const vigor = (0.5 + energy / 170) * (1 - 0.5 * fatiguePressure(fatigue))
  const scale = (excess: number) => Math.max(0, excess) * vigor / 8
  return {
    curiosity: scale(curiosity - 59), social: scale(social - 54), sharing: scale(sharing - 41),
    focus: scale(focus - 69), satisfaction: scale(46 - satisfaction)
  }
}

// Project each axis with the same recovery curve as the status view. Sample
// the faster axes more closely at first. Within each band solve the leaky accumulator
// analytically: load(t) = target + (load(0) - target) exp(-t / 2h).
function project(rhythm: Rhythm, now: number, mode: 'advance' | 'review' | 'forecast') {
  const needs = { ...rhythm.needs }, review = { ...rhythm.needReview }
  const deadlines = new Map<Need, { at: number; pressure: number }>()
  const current = { ...needs }
  // Only established interests influence resting levels. Leave unrelated histories out of the projection.
  const forecast: Rhythm = { ...rhythm, feelings: undefined, topics: rhythm.topics.flatMap(row =>
    row.interest ? [{ topic: row.topic, interest: row.interest, motives: [] }] : []) }
  const elapsed = Math.max(0, (now - rhythm.at) / hour)
  const hours = mode === 'forecast' ? Math.max(24, elapsed) : elapsed
  // Include the instant a review starts, even if fatigue clears exactly at a band boundary.
  for (let start = 0; start < hours || (mode === 'review' && start === hours);) {
    const end = Math.min(hours, start < 4 ? start + 0.25 : start < 12 ? start + 0.5 : start * 2)
    const at = rhythm.at + start * hour
    const mind = recover(forecast, at).affect
    const target = pressure(mind)
    const ready = mode !== 'advance' && mind.energy >= 45 && mind.fatigue <= 40
    const retention = Math.exp(-(end - start) / 2)
    const sample = mode === 'forecast' && elapsed >= start && elapsed < end ? Math.exp(-(elapsed - start) / 2) : undefined
    for (const axis of axes) {
      const load = needs[axis] ?? 0, level = target[axis]
      const evolve = (value: number, decay = retention) => Math.min(1, value + (level - value) * (1 - decay))
      if (sample !== undefined) current[axis] = evolve(load, sample)
      const updated = evolve(load)
      needs[axis] = updated
      // A fresh review clock follows the same curve from zero until it catches up.
      const clock = review[axis] ?? load
      const next = review[axis] === undefined ? updated : evolve(clock)
      if (next >= 1) delete review[axis]
      else if (review[axis] !== undefined) review[axis] = next
      if (ready && level > 0 && !deadlines.has(axis) && (clock >= 1 || next >= 1)) {
        const delay = clock >= 1 ? 0 : 2 * Math.log((level - clock) / (level - 1))
        deadlines.set(axis, { at: at + Math.ceil(delay * hour), pressure: level })
      }
    }
    if (start === hours) break
    start = end
  }
  return { needs, review, deadlines, current: elapsed === hours ? needs : current }
}

function save(rhythm: Rhythm, needs: Loads, review: Loads) {
  rhythm.needs = needs
  if (Object.keys(review).length) rhythm.needReview = review
  else delete rhythm.needReview
}

export function advanceNeeds(previous: Rhythm | undefined, next: Rhythm, reviewed: boolean, reviewedAt = next.at): void {
  if (!previous) return
  const { needs, review, deadlines } = project(previous, next.at, reviewed ? 'review' : 'advance')
  if (reviewed) {
    for (const [axis, { at }] of deadlines) if (at <= reviewedAt) review[axis] = 0
  }
  save(next, needs, review)
}

export function satisfyNeeds(rhythm: Rhythm, axes: readonly Need[]): void {
  const needs = { ...rhythm.needs }, review = { ...rhythm.needReview }
  for (const axis of axes) {
    needs[axis] = 0
    delete review[axis]
  }
  save(rhythm, needs, review)
}

export function needCandidates(rhythm: Rhythm, now: number) {
  const { deadlines, current } = project(rhythm, now, 'forecast')
  return [...deadlines].sort(([, a], [, b]) => a.at - b.at || b.pressure - a.pressure)
    .map(([axis, { at }]) => ({ axis, at, reason: reasons[axis], strength: (current[axis] ?? 0) * 100 }))
}

export function needDeadline(rhythm: Rhythm): { at: number; reason: string } | undefined {
  // Forecast one day from the saved event. The random clock revisits it within eight hours.
  const first = needCandidates(rhythm, rhythm.at)[0]
  return first && { at: first.at, reason: first.reason }
}
