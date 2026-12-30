import { expect, it } from 'vitest'
import { opportunities } from '../../../../src/main/bots/autonomy/cues'
import { longingCues, noteLonging } from '../../../../src/main/bots/evolution/longing'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { recordMotive } from '../../../../src/main/bots/thinking/motives'
import { thoughtDrive } from '../../../../src/main/bots/thinking/motivation'
import { thoughtDefaults } from '../../../../src/shared/bots'

const day = 86_400_000

it('weights longing by the original encounter and keeps concerns in their own chat', () => {
  const state = recover(undefined, day)
  const person = 'qq:41'
  recordMotive(state.topics, { person, room: 'a', kind: '关系', topic: '旅行' }, {})
  for (const room of ['a', 'b']) {
    noteLonging(state, [0, day].map(at => ({ person, room, at, replyId: `${room}:${at}` })), [])
  }
  const [closer, other] = longingCues(state, day)
  expect(closer!.strength).toBeGreaterThan(other!.strength)
  expect(other!.strength).toBeGreaterThan(0)
  expect(closer!.strength).toBeLessThanOrEqual(100)
  expect(opportunities(state, other!.at, false, false).some(cue => cue.kind === 'longing')).toBe(false)
})

it('combines solitude and due longing once while respecting disabled initiative', () => {
  const now = 4 * day
  const { plan } = thoughtDrive(recover(undefined, now), { ...thoughtDefaults, initiative: 0 }, () => 0)
  const alone = plan(now, now - 2 * day)
  const both = plan(now, now - 2 * day, undefined, 50)
  expect(alone.cues.contact).toBeCloseTo(1 - Math.exp(-1))
  expect(both.cues.contact).toBeCloseTo(1 - Math.exp(-1) / 2)
  expect(both.cues.boost).toBeGreaterThan(alone.cues.boost)
  expect(both.consider).toBe(false)
  expect(plan(now, now, undefined, 100).cues.contact).toBe(1)
})
