import { expect, it } from 'vitest'
import { advanceNeeds, needCandidates, needDeadline, satisfyNeeds } from '../../../../src/main/bots/autonomy/needs'
import { affect, type Affect } from '../../../../src/main/bots/evolution/affect'
import { recover, type Rhythm } from '../../../../src/main/bots/evolution/rhythm'

const hour = 3_600_000
const at = 10 * hour
function state(change: Partial<Affect> = {}): Rhythm {
  return { at, topics: [], affect: { ...affect(undefined, 'read', undefined, at), ...change } }
}

it('leaves the baseline to random thoughts and predicts absolute, repeatable deadlines for competing needs', () => {
  expect(needDeadline(state())).toBeUndefined()
  for (const [change, reason] of [
    [{ curiosity: 100 }, '好奇'], [{ social: 100 }, '社交'], [{ sharing: 100 }, '分享'],
    [{ focus: 100 }, '专注'], [{ satisfaction: 0 }, '满足']
  ] as const) {
    const rhythm = state(change)
    const deadline = needDeadline(rhythm)!
    expect(deadline.reason).toContain(reason)
    expect(deadline.at).toBeGreaterThan(at)
    expect(needDeadline(rhythm)).toEqual(deadline)
    expect(rhythm.needs).toBeUndefined()
  }
  expect(needDeadline(state({ social: 90, sharing: 100 }))?.reason).toContain('分享')
})

it('waits for both energy and fatigue to recover before considering accumulated demand', () => {
  const tired = state({ social: 100, energy: 0, fatigue: 100 })
  const deadline = needDeadline(tired)!
  expect(deadline.at).toBeGreaterThanOrEqual(at + 3 * hour)
  expect(deadline.reason).toContain('社交')
  expect(recover(tired, deadline.at).affect.energy).toBeGreaterThanOrEqual(45)
  expect(needDeadline(state({ social: 100, energy: 0 }))!.at).toBeGreaterThan(at + 2 * hour)
  tired.needs = { social: 1, sharing: 1 }
  tired.affect!.sharing = 100
  const rested = recover(tired, at + hour)
  advanceNeeds(tired, rested, true)
  expect(rested.needReview).toBeUndefined()
  const candidates = needCandidates(rested, rested.at)
  const ready = recover(rested, candidates[0].at).affect
  expect(ready.energy).toBeGreaterThanOrEqual(45)
  expect(ready.fatigue).toBeLessThanOrEqual(40)
  expect(candidates[0]).toMatchObject({ axis: 'social', strength: 100 })
  // Sharing fades faster than social drive while the agent is exhausted.
  expect(ready.sharing).toBeLessThan(ready.social)
  const projected = recover(rested, candidates[0].at)
  advanceNeeds(rested, projected, false)
  expect(candidates.some(item => item.axis === 'sharing')).toBe(ready.sharing > 41 && projected.needs?.sharing === 1)
})

it('retains unmet pressure and only restarts the review clock for due needs', () => {
  const high = state({ curiosity: 70 })
  const { at: _, ...resting } = high.affect!
  high.resting = resting
  const due = needDeadline(high)!.at
  const partial = recover(high, at + hour)
  advanceNeeds(high, partial, false)
  expect(partial.needs?.curiosity).toBeGreaterThan(0)
  expect(needDeadline(partial)?.at).toBe(due)
  const overdue = recover(partial, due + hour)
  advanceNeeds(partial, overdue, false)
  expect(needDeadline(overdue)?.at).toBe(overdue.at)
  const considered = recover(overdue, overdue.at)
  advanceNeeds(overdue, considered, true)
  expect(considered.needs?.curiosity).toBe(1)
  const reset = { ...considered, needs: undefined, needReview: undefined }
  expect(needDeadline(considered)).toEqual(needDeadline(reset))
  expect(needDeadline(considered)!.at).toBeGreaterThan(considered.at)
  const early = recover(considered, considered.at + hour)
  advanceNeeds(considered, early, true)
  expect(needDeadline(early)).toEqual(needDeadline(considered))
  expect(needCandidates(early, early.at)[0].strength).toBe(100)
  const newUrge = recover(state(), at + hour)
  newUrge.affect.social = 100
  advanceNeeds(state(), newUrge, false)
  expect(newUrge.needs?.social).toBe(0)
})

it('measures current strength without moving future deadlines and leaves arrivals during thought independent', () => {
  const high = state({ sharing: 100, curiosity: 80 })
  const [first, second] = needCandidates(high, at)
  expect([first.axis, second.axis]).toEqual(['sharing', 'curiosity'])
  expect(first.strength).toBe(0)
  const projected = needCandidates(high, first.at)
  expect(projected[0]).toEqual({ ...first, strength: 100 })
  expect(projected[1].at).toBe(second.at)
  expect(projected[1].strength).toBeGreaterThan(0)
  expect(projected[1].strength).toBeLessThan(100)
  const written = recover(high, second.at + 1000)
  advanceNeeds(high, written, true, first.at)
  expect(written.needReview).toEqual({ sharing: 0 })
  expect(needDeadline(written)).toEqual({ at: written.at, reason: second.reason })
})

it('orders simultaneous axes by pressure and clears only the satisfied ones', () => {
  const high = state({ sharing: 100, curiosity: 80, social: 90 })
  high.needs = { sharing: 1, curiosity: 1, social: 1 }
  expect(needCandidates(high, at).map(row => row.axis)).toEqual(['sharing', 'social', 'curiosity'])
  const next = recover(high, at)
  advanceNeeds(high, next, true)
  satisfyNeeds(next, ['social', 'sharing'])
  expect(next.needs).toMatchObject({ sharing: 0, social: 0, curiosity: 1 })
  expect(next.needReview).toEqual({ curiosity: 0 })
  expect(high.needs).toEqual({ sharing: 1, curiosity: 1, social: 1 })
})
