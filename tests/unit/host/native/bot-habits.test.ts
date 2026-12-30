import { expect, it } from 'vitest'
import { habitCues, noteHabit, reviewHabit } from '../../../../src/main/bots/evolution/habits'
import type { Rhythm } from '../../../../src/main/bots/evolution/rhythm'

const local = (day: number, hour = 9) => new Date(2026, 0, day, hour).getTime()
const name = '一起复盘今日进展'
function weekdays() {
  const state: Rhythm = { at: local(5), topics: [] } // Monday
  for (const day of [5, 6, 7]) {
    state.at = local(day)
    noteHabit(state, name, `message:${day}`)
  }
  return state
}

it('learns a specific local routine from distinct evidence days in the same time band', () => {
  const state: Rhythm = { at: local(5), topics: [] }
  for (const id of ['a', 'b', 'c']) noteHabit(state, name, id)
  state.at = local(6)
  noteHabit(state, name, 'a')
  state.at = local(7, 21)
  noteHabit(state, name, 'd')
  state.at = local(8)
  noteHabit(state, `  ${name}  `, 'e')
  expect(habitCues(state, local(9))).toEqual([])
  state.at = local(9)
  noteHabit(state, name, 'f')
  expect(habitCues(state, local(10))).toMatchObject([{ kind: 'habit', at: local(12), label: expect.stringContaining(name) }])
})

it('offers one opportunity per day, skips missed hours and separates review from fresh evidence', () => {
  const state = weekdays()
  const [cue] = habitCues(state, local(8, 8))
  expect(cue!.at).toBe(local(8))
  expect(habitCues(state, local(8, 10))[0]!.at).toBe(local(9))
  state.at = local(8)
  reviewHabit(state, cue!)
  noteHabit(state, name, 'wake:today')
  const [next] = habitCues(state, state.at)
  expect(next!.at).toBe(local(9))
  expect(next!.key).not.toBe(cue!.key)
  expect(habitCues(state, local(19))).toEqual([])
  const reinforced = weekdays()
  reviewHabit(reinforced, cue!)
  reinforced.at = local(9, 0)
  noteHabit(reinforced, name, 'message:8', local(8))
  expect(habitCues(reinforced, local(8))[0]!.at).toBe(local(9))
  expect(habitCues(reinforced, local(19))[0]!.at).toBe(local(19))
  expect(habitCues(reinforced, local(40))).toEqual([])
})
