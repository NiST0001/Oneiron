import { expect, it } from 'vitest'
import { experience, motivation, recover, tempo } from '../../../../src/main/bots/evolution/rhythm'
import { recordAction } from '../../../../src/main/bots/feedback/responses'
import { thoughtDrive } from '../../../../src/main/bots/thinking/motivation'
import { thoughtDefaults } from '../../../../src/shared/bots'

const hour = 3_600_000
const local = (day: number, slot = 9) => new Date(2026, 0, day, slot).getTime()

it('cools shared exposure separately from lasting interest and ignores duplicate evidence', () => {
  const at = local(1)
  const first = experience(undefined, 'chat', { topic: '星空', id: 'message:a' }, undefined, at)
  const alias = { topic: '观星', sameAs: '星空', id: 'message:b' }
  const next = experience(first, 'chat', alias, undefined, at)
  const repeat = experience(next, 'chat', alias, undefined, at)
  expect(tempo(repeat).saturation).toEqual([{ topic: '星空', freshness: 49 }])
  const rested = recover(repeat, at + 4 * hour)
  expect(tempo(rested).saturation).toEqual([{ topic: '星空', freshness: 75 }])
  expect(motivation(rested).interests).toEqual(motivation(next).interests)
  const weight = (state: typeof next) => thoughtDrive(state, thoughtDefaults, () => 0).interests[0]!.strength
  expect(weight(rested)).toBeGreaterThan(weight(next))
  expect(next.topics[0]!.saturation).toBe(51)
})

it('learns active local hours across days, not from bursts or scheduled thoughts', () => {
  const chat = experience(undefined, 'chat', undefined, undefined, local(1))
  const burst = experience(chat, 'chat', undefined, undefined, local(1))
  expect(burst.activity).toEqual(chat.activity)
  expect(tempo(experience(burst, 'thought', undefined, undefined, local(2))).routine).toBe(0)
  const next = experience(burst, 'chat', undefined, undefined, local(2))
  const active = recover(next, local(3, 10)), idle = recover(next, local(3, 16))
  expect(tempo(active).routine).toBeGreaterThan(0)
  expect(tempo(idle).routine).toBeLessThan(0)
  expect(motivation(active).pace).toBeGreaterThan(motivation(idle).pace)
  expect(tempo(recover(next, local(31))).routine).toBe(0)
})

it('compresses focused time and stretches a pending wait while preserving the actual clock', () => {
  const at = local(1)
  const state = experience(undefined, 'tool', undefined, { focus: 10 }, at)
  const work = tempo(recover(state, at + hour))
  expect(work).toMatchObject({ flow: '专注', elapsedMinutes: 60 })
  expect(work.feltMinutes!).toBeLessThan(60)
  state.responses = recordAction([], 'user', '旅行', '分享', 'r1', at)
  const wait = tempo(recover(state, at + hour))
  expect(wait).toMatchObject({ flow: '等待', elapsedMinutes: 60 })
  expect(wait.feltMinutes!).toBeGreaterThan(60)
  expect(tempo(recover(state, at + 24 * hour)).flow).toBe('平常')
})
