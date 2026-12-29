import { expect, it } from 'vitest'
import { experience, recover } from '../../../../src/main/bots/evolution/rhythm'
import { affect, connection, resting } from '../../../../src/main/bots/evolution/affect'

it('recovers toward individual levels from related, stable traits with opposite poles', () => {
  const start = affect(undefined, 'read', undefined, 0)
  const links = [{ index: 1, axis: 'social', direction: 1 }, { index: 1, axis: 'sharing', direction: -1 }]
  const after = (stability: number) => affect(start, 'read', undefined, 24 * 3600000,
    resting([{ value: 0.8, confidence: 0.9, stability }], links))
  expect(after(1).social).toBeGreaterThan(after(0).social)
  expect(after(1).sharing).toBeLessThan(after(0).sharing)
  expect(after(1).focus).toBe(start.focus)
})

it('uses confirmed outward bonds, independent interests, feedback and spaced practice', () => {
  const link = { from: 'self', to: 'user', status: 'confirmed' as const, label: '朋友' }
  const value = connection([link, { ...link, from: 'user', to: 'self' }, { ...link, to: 'b', status: 'reported' }],
    [1,2,3].map(index => ({ index, direction: 1 })))
  expect(value).toBe(0.5)
  const state = experience(experience(undefined, 'tool'), 'tool')
  expect(state.practice?.days).toBe(1)
  const at = state.at + 24 * 3600_000
  const plain = recover({ ...state, practice: undefined }, at).affect!
  state.topics = [{ topic: '天文', interest: { strength: 50, sources: ['a','b'] }, motives: [] }]
  state.rapport = { value: value!, at: state.at }
  state.responses = [{ id: '1', at: state.at, person: 'user', topic: '天文', behavior: '分享', score: 0.7, signal: '欢迎', replies: ['a'] }]
  const rich = recover(state, at).affect!
  for (const key of ['focus','social','sharing','curiosity','satisfaction'] as const) expect(rich[key]).toBeGreaterThan(plain[key])
  expect(recover(state, at).affect).toEqual(rich)
  const tired = { ...plain, fatigue: 95 }
  expect(affect(tired, 'chat', undefined, at).focus).toBeLessThan(affect(plain, 'chat', undefined, at).focus)
})

it('applies fatigue pressure after hourly recovery, keeping event costs separate', () => {
  const initial = { ...affect(undefined, 'read', undefined, 0), fatigue: 90 }
  const now = 3_600_000
  expect(recover({ at: 0, fatigue: 90, topics: [] }, now).affect.fatigue).toBe(70)
  expect(affect(initial, 'chat', undefined, now)).toMatchObject({ fatigue: 72, energy: 82, focus: 63.5 })
})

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
