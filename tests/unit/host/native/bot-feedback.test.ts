import { expect, it } from 'vitest'
import { feedbackFor, learnFeedback, recordAction } from '../../../../src/main/bots/cognition/feedback'

const day = 86_400_000
const sent = recordAction(undefined, 'a', '流星雨', '提醒', 'sent', 1)
const welcome = { id: 'sent', signal: '欢迎' }

it('attributes semantic feedback to a prior action and its actual recipient only once', () => {
  for (const [person, feedback, at] of [
    ['b', welcome, 2], ['a', welcome, 0], ['a', { ...welcome, id: 'other' }, 2],
    ['a', { ...welcome, signal: '沉默' }, 2], ['a', '谢谢提醒', 2]
  ] as const) expect(learnFeedback(sent, person, 'r', feedback, at)).toBe(sent)
  const liked = learnFeedback(sent, 'a', 'r', welcome, 2)
  const continued = { id: 'sent', signal: '主动延续' }
  expect(learnFeedback(liked, 'a', 'r', continued, 3)).toBe(liked)
  const next = learnFeedback(liked, 'a', 'r2', continued, 3)
  expect(learnFeedback(next, 'a', 'r3', continued, 4)).toBe(next)
  expect(feedbackFor(next, 'a', 3)[0]!.score).toBeGreaterThan(feedbackFor(liked, 'a', 3)[0]!.score)
  expect(feedbackFor(next, 'b')).toEqual([])
})

it('learns across deliveries within the same person, topic and behavior', () => {
  const liked = learnFeedback(sent, 'a', 'r', welcome, 2)
  const next = recordAction(liked, 'a', '流星雨', '提醒', 'next', 3)
  expect(recordAction(next, 'a', '流星雨', '提醒', 'next', 4)).toBe(next)
  expect(learnFeedback(next, 'a', 'late', welcome, 5)).toBe(next)
  const other = recordAction(recordAction(next, 'a', '流星雨', '分享', 'share', 4), 'a', '日食', '提醒', 'eclipse', 5)
  expect(feedbackFor(other, 'a', 6).map(row => row.score)).toEqual([0, 0, expect.any(Number)])
  expect(feedbackFor(other, 'a', 6)[2]!.score).toBeGreaterThan(0)
})

it('lets silence and pauses expire but keeps a refusal until explicit resumption', () => {
  expect(feedbackFor(sent, 'a', day)[0]).toMatchObject({ signal: '待回应', blocked: true })
  const quiet = feedbackFor(sent, 'a', day + 1)[0]!
  expect(quiet).toMatchObject({ signal: '沉默', blocked: false })
  expect(quiet.score).toBeLessThan(0)
  const pause = learnFeedback(sent, 'a', 'r', { id: 'sent', signal: '暂缓' }, 2)
  expect(feedbackFor(pause, 'a', day + 1)[0]!.blocked).toBe(true)
  expect(feedbackFor(pause, 'a', day + 2)[0]!.blocked).toBe(false)
  const stop = learnFeedback(pause, 'a', 'stop', { id: 'sent', signal: '拒绝' }, 3)
  expect(learnFeedback(stop, 'a', 'r2', welcome, 4)).toBe(stop)
  expect(feedbackFor(stop, 'a', day * 100)[0]!.blocked).toBe(true)
  const resumed = learnFeedback(stop, 'a', 'resume', { id: 'sent', signal: '恢复' }, 5)
  expect(feedbackFor(resumed, 'a', 6)[0]).toMatchObject({ signal: '恢复', blocked: false, score: 0 })
})
