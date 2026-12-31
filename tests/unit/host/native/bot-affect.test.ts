import { expect, it } from 'vitest'
import { experience, recover } from '../../../../src/main/bots/evolution/rhythm'
import { connection } from '../../../../src/main/bots/evolution/social'
import { affect, resting } from '../../../../src/main/bots/evolution/affect'
import { conversationPace } from '../../../../src/main/bots/thinking/social-drive'
import { absorb } from '../../../../src/main/bots/thinking/psyche'

it('changes initiative, follow-ups and closure smoothly with independent demand and capacity', () => {
  const mind = affect(undefined, 'read')
  const pace = (social: number, tolerance: number) => conversationPace({ ...mind, social, tolerance })
  const eager = pace(90, 90), drained = pace(90, 10), content = pace(10, 90)
  expect(eager.initiate).toBeGreaterThan(drained.initiate)
  expect(drained.initiate).toBeGreaterThan(content.initiate)
  expect(drained.followUp).toBeLessThan(content.followUp)
  expect(drained.wrapUp).toBeGreaterThan(content.wrapUp)
  for (const point of [15, 35]) {
    expect(pace(point - 0.01, 65).initiate).toBeCloseTo(pace(point + 0.01, 65).initiate, 1)
  }
})

it('separates demand from capacity and upgrades old readings without a time step', () => {
  const start = affect(undefined, 'read', undefined, 0)
  const old = JSON.parse(JSON.stringify({ ...start, social: 8, tolerance: undefined }))
  expect(affect(old, 'read', undefined, 0)).toMatchObject({ social: 8, tolerance: 75 })
  const hint = { social: 10, tolerance: -10, satisfaction: 10 }
  const plain = affect(start, 'chat', hint, 0)
  expect(plain).toMatchObject({ social: 49.5, tolerance: 74.9 })
  expect(plain.satisfaction).toBeLessThan(54)
  expect(affect(start, 'chat', hint, 0, undefined, undefined, { listening: true }))
    .toMatchObject({ social: 50, tolerance: 75 })
  expect(affect({ ...start, tolerance: 15 }, 'read', undefined, 3 * 3600_000).tolerance).toBeCloseTo(45)
})

it('settles one experience, restores capacity and eases fatigue with a trusted peer', () => {
  const now = Date.now(), state = recover(undefined, now)
  state.affect.fatigue = 40
  state.rapport = { bonds: { user: 0.75, other: 0 }, at: now, value: 0.25 }
  const talk = (extra = {}) => absorb(state, 'chat', { exchange: '被理解', ...extra },
    [{ person: 'user', replyId: 'r' }], undefined, undefined, { network: true })
  const warm = talk()
  expect(warm.affect.tolerance).toBeGreaterThan(75)
  expect(warm.affect.fatigue).toBeLessThan(39.9)
  expect(warm.rapport!.bonds!.user).toBeGreaterThan(0.75)
  expect(warm.rapport!.bonds!.other).toBe(0)
  expect(talk({ affect: { satisfaction: 10 } }).affect.tolerance).toBeCloseTo(warm.affect.tolerance)
  expect(talk({ exchange: '持续打扰' }).affect.tolerance).toBeLessThan(75)
})

it('charges a shared batch once by unique speaker and lets pressure fade during silence', () => {
  const start = { ...recover(undefined, 0), rapport: { at: 0, value: 0, bonds: { friend: 1, tense: -1 } } }
  const chat = (...people: string[]) => experience(start, 'chat', undefined, undefined, 0, {},
    people.map(person => ({ person, replyId: person })))
  expect(chat('friend').affect.tolerance).toBeCloseTo(74.95)
  expect(chat('tense').affect.tolerance).toBeCloseTo(74.85)
  expect(chat('friend', 'friend', 'tense').affect.tolerance).toBeCloseTo(74.9)
  const first = chat('unknown')
  const burst = experience(first, 'chat', undefined, undefined, 0)
  expect(first.affect.tolerance - burst.affect.tolerance).toBeGreaterThan(0.1)
  const later = experience(burst, 'chat', undefined, undefined, 300_000, { listening: true })
  expect(later.lastContact).toBe(0)
  expect(later.activity).toEqual(first.activity)
  expect(later.affect.social).toEqual(recover(burst, later.at).affect.social)
  expect(experience(later, 'chat', undefined, undefined, later.at).conversationDensity).toBe(2)
})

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
    [1,2,3].map(index => ({ index, direction: 1 })), undefined, 0)
  expect(value).toEqual({ value: 0.5, bonds: { user: 1 }, at: 0 })
  const month = 30 * 86_400_000
  const next = connection([{ ...link, to: 'b' }], [{ index: 1, direction: -1 }], value, month)
  expect(next?.bonds).toEqual({ user: 0.5, b: -1 })
  expect(connection([], undefined, next, month)).toBe(next)
  expect(connection([{ ...link, status: 'ended' }], undefined, next, month)?.bonds).toEqual({ b: -1 })
  const state = experience(experience(undefined, 'tool'), 'tool')
  expect(state.practice?.days).toBe(1)
  const at = state.at + 24 * 3600_000
  const plain = recover({ ...state, practice: undefined }, at).affect!
  state.topics = [{ topic: '天文', interest: { strength: 50, sources: ['a','b'] }, motives: [] }]
  state.rapport = { ...value!, at: state.at }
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
  const rested = affect(initial, 'read', undefined, now)
  expect(rested.fatigue).toBeCloseTo(90 * 0.5 ** (1 / 2.5))
  expect(recover({ at: 0, fatigue: 90, topics: [] }, now).affect.fatigue).toBe(rested.fatigue)
  const chat = affect(initial, 'chat', undefined, now)
  expect(chat).toEqual(affect(rested, 'chat', undefined, now))
  expect(chat.fatigue).toBe(rested.fatigue)
  expect(chat.focus).toBeLessThan(rested.focus)
})

it('charges no fixed cost for thinking or acting and applies explicit rest once', () => {
  const thought = affect(undefined, 'thought', undefined, 0)
  const wake = affect(thought, 'wake', undefined, 0)
  const rest = affect({ ...wake, fatigue: 12 }, 'rest', { fatigue: 10, energy: -10 }, 0)
  expect([thought.fatigue, wake.fatigue, rest.fatigue]).toEqual([0, 0, 0])
  expect([thought.energy, wake.energy, rest.energy]).toEqual([85, 85, 93])
  const first = affect(rest, 'read', { fatigue: 10 }, 3_600_000)
  expect(first.fatigue).toBe(0)
  expect(affect(first, 'read', undefined, 7_200_000).energy).toBeCloseTo(affect(rest, 'read', undefined, 7_200_000).energy)
  expect(affect(first, 'read', undefined, 10_800_000).fatigue).toBe(0)
})

it('keeps repeated chat affordable even with a successful tool on every turn', () => {
  let chat = affect(undefined, 'read', undefined, 0), work = chat, stressed = chat
  for (let i = 0; i < 20; i++) {
    chat = affect(chat, 'chat', undefined, 0)
    work = affect(affect(work, 'chat', undefined, 0), 'tool', undefined, 0)
    stressed = affect(stressed, 'chat', { fatigue: 10, energy: -10 }, 0)
  }
  for (const row of [chat, work, stressed]) expect(row).toMatchObject({ energy: 85, fatigue: 0 })
})

it('follows distinct half-lives, a local energy cycle and personality-dependent recovery', () => {
  const hour = 3_600_000
  const at = new Date(2026, 0, 14, 3).getTime()
  const initial = affect(undefined, 'read', undefined, at)
  const high = { ...initial, curiosity: 95, social: 90, sharing: 75, focus: 95, satisfaction: 90 }
  const later = (hours: number) => affect(high, 'read', undefined, at + hours * hour)
  expect(later(8).curiosity).toBeCloseTo(75)
  expect(later(9).social).toBeCloseTo(70)
  expect(later(1.5).sharing).toBeCloseTo(55)
  expect(later(1).focus).toBeCloseTo(80)
  expect(later(6).satisfaction).toBeCloseTo(70)
  expect(later(12).energy).toBeGreaterThan(later(24).energy)
  const focused = { ...initial, focus: 80 }
  const flow = affect(high, 'tool', undefined, at)
  expect(flow.focus - high.focus).toBeLessThan(affect(initial, 'tool', undefined, at).focus - initial.focus)
  expect(affect(high, 'read', undefined, at + hour, initial, focused).focus).toBeGreaterThan(later(1).focus)
  const social = { ...initial, social: 65 }
  expect(affect(initial, 'chat', undefined, at, initial, social).tolerance).toBeGreaterThan(74.9)
  const chatted = experience(undefined, 'chat', undefined, undefined, at)
  expect(recover(chatted, at + 24 * hour).affect.social).toBeGreaterThan(54)
})

it('adds semantic changes to everyday activity without changing the source snapshot', () => {
  const before = affect(undefined, 'read', undefined, 1)
  const chat = affect(before, 'chat', { satisfaction: 6, curiosity: -3, focus: '5', at: 20 }, 1)
  expect(chat.satisfaction).toBeCloseTo(before.satisfaction + 3 * Math.tanh(1))
  expect(chat.curiosity).toBeCloseTo(before.curiosity - 3 * Math.tanh(0.5))
  expect(chat).toMatchObject({ focus: before.focus, at: 1 })
  expect(chat.social).toBeLessThan(before.social)
  expect(chat.sharing).toBeLessThan(before.sharing)
  const tool = affect(chat, 'tool', { curiosity: 100 }, 1)
  expect(tool.curiosity).toBeLessThanOrEqual(chat.curiosity + 3)
  expect(tool.energy).toBe(chat.energy)
  expect(tool.fatigue).toBe(chat.fatigue)
})
