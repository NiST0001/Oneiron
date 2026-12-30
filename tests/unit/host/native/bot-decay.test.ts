import { expect, it } from 'vitest'
import { retention } from '../../../../src/main/bots/evolution/decay'
import { slotStats } from '../../../../src/main/bots/evolution/tempo'

it('keeps the same half-life across units and consecutive updates', () => {
  expect(retention(0, 14)).toBe(1)
  expect(retention(14, 14)).toBe(0.5)
  expect(retention(28 * 24, 14 * 24)).toBe(0.25)
  expect(retention(3, 14) * retention(11, 14)).toBeCloseTo(0.5)
})

it('counts nearby days once, wrapping midnight only for conversation activity', () => {
  const activity = [{ day: 28, hours: [0, 1] }, { day: 14, hours: [23] }, { day: 0, hours: [0] }]
  expect(slotStats(activity, 28, 0)).toMatchObject({ days: 2, weight: 1.5, support: 1.5, matches: 2 })
  const habits = [{ day: 14, slot: 1 }, { day: 13, slot: 23 }, { day: 0, slot: 0 }]
  expect(slotStats(habits, 28, 0)).toMatchObject({ days: 2, support: 0.5, matches: 1, sum: 1 })
})
