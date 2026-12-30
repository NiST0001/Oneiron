import { expect, it } from 'vitest'
import { addFeeling, feelingCues, feelingView, reviewFeeling, type FeelingState } from '../../../../src/main/bots/evolution/feelings'
import { recover } from '../../../../src/main/bots/evolution/rhythm'

const minute = 60_000
const spark = { emotion: '惊喜', cause: '新发现', intensity: 50 } as const

it('combines repeated and mixed feelings into one opportunity and brings stronger pressure forward', () => {
  const state: FeelingState = {}
  addFeeling(state, spark, 0)
  expect(feelingCues(state, 0)).toEqual([])
  addFeeling(state, spark, 0)
  const [single] = feelingCues(state, 0)
  expect(single).toMatchObject({ kind: 'feeling', at: 22.5 * minute })
  const mixed: FeelingState = {}
  addFeeling(mixed, spark, 0)
  addFeeling(mixed, { emotion: '紧张', cause: '交流', intensity: 50 }, 0)
  expect(feelingCues(mixed, 0)).toEqual([expect.objectContaining({ at: single!.at, label: expect.stringMatching(/紧张.*惊喜/) })])
  addFeeling(mixed, { ...spark, intensity: 100 }, minute)
  expect(feelingCues(mixed, minute)[0]?.at).toBe(11 * minute)
})

it('keeps the deadline across reads and drops an opportunity when pressure fades or is released', () => {
  const state = recover(undefined, 0)
  addFeeling(state, { ...spark, intensity: 80 }, 0)
  const [cue] = feelingCues(state, 0)
  const later = recover(state, 15 * minute)
  expect(feelingCues(later, 20 * minute)).toEqual([cue])
  expect(feelingCues(later, 60 * minute)).toEqual([])
  later.feelings![0]!.intensity = 40
  expect(feelingCues(later, 20 * minute)).toEqual([])
})

it('consumes only the observed opportunity, preserving both residual feelings and concurrent stimuli', () => {
  const state: FeelingState = {}
  addFeeling(state, { ...spark, intensity: 90 }, 0)
  const old = feelingCues(state, 15 * minute)[0]!
  addFeeling(state, spark, 15 * minute)
  const current = feelingCues(state, 15 * minute)[0]!
  expect(current.at).toBe(old.at)
  reviewFeeling(state, old)
  expect(feelingCues(state, 15 * minute)).toEqual([current])
  const before = feelingView(state, 15 * minute)
  reviewFeeling(state, current)
  expect(feelingView(state, 15 * minute)).toEqual(before)
  expect(feelingCues(state, 15 * minute)).toEqual([])
  addFeeling(state, spark, 15 * minute)
  reviewFeeling(state, current)
  expect(feelingCues(state, 15 * minute)).toHaveLength(1)
})
