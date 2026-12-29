import { expect, it } from 'vitest'
import { affect } from '../../../../src/main/bots/cognition/affect'

it('keeps reflection and wake costs, recovering once across intermediate reads', () => {
  const thought = affect(undefined, 'thought', undefined, 0)
  const wake = affect(thought, 'wake', undefined, 0)
  const rest = affect(wake, 'rest', undefined, 0)
  expect([thought.fatigue, wake.fatigue, rest.fatigue]).toEqual([16, 40, 48])
  const first = affect(rest, 'read', { fatigue: 10 }, 3_600_000)
  expect(first.fatigue).toBe(28)
  expect(affect(first, 'read', undefined, 7_200_000).energy).toBeCloseTo(affect(rest, 'read', undefined, 7_200_000).energy)
  expect(affect(first, 'read', undefined, 10_800_000).fatigue).toBe(0)
})

it('adds semantic changes to everyday activity without changing the source snapshot', () => {
  const before = affect(undefined, 'read', undefined, 1)
  const chat = affect(before, 'chat', { satisfaction: 6, curiosity: -3, focus: '5', at: 20 }, 1)
  expect(chat).toMatchObject({ satisfaction: before.satisfaction + 6, curiosity: before.curiosity - 3, focus: before.focus, at: 1 })
  expect(chat.social).toBeLessThan(before.social)
  expect(chat.sharing).toBeLessThan(before.sharing)
  const tool = affect(chat, 'tool', { curiosity: 100 }, 1)
  expect(tool.curiosity).toBe(chat.curiosity + 10)
  expect(tool.energy).toBeLessThan(chat.energy)
  expect(tool.fatigue).toBeGreaterThan(chat.fatigue)
})
