import { expect, it } from 'vitest'
import { feedbackFor, learnFeedback, recordAction } from '../../../../src/main/bots/feedback/responses'
import { absorb, contact, perspective, responses, withheld } from '../../../../src/main/bots/thinking/psyche'
import { recover } from '../../../../src/main/bots/evolution/rhythm'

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

it('pauses other topics for a day and matches refusals by the original private topic', () => {
  const state = recover()
  const action = { topic: '流星雨', behavior: '提醒' }
  contact(state, { id: 'sent', person: 'user', at: 1, text: action.topic }, action)
  const other = { topic: '日食', behavior: '分享' }
  const reply = (signal: string) => absorb(state, 'chat', { feedback: { id: 'sent', signal } },
    [{ person: 'user', replyId: 'reply', at: 2 }])
  const paused = reply('暂缓')
  expect(withheld(responses(paused, day + 1), 'user', other)).toBe(true)
  expect(withheld(responses(paused, day + 1), 'bot:b', other)).toBe(false)
  expect(withheld(responses(paused, day + 2), 'user', other)).toBe(false)
  const history = responses(reply('拒绝'))
  expect(JSON.stringify(history)).not.toContain(action.topic)
  expect(withheld(history, 'user', { ...action, topic: ' 流星雨 ' })).toBe(true)
  expect(withheld(history, 'user', { ...action, topic: '交流' })).toBe(false)
  expect(withheld(history, 'user', { ...action, behavior: '分享' })).toBe(false)
})

it('matches single and batched reactions to the same speaker sequence even in a one-message window', () => {
  const state = recover()
  contact(state, { id: 'sent', room: 'g', at: 1, text: 'hi' })
  const speakers = [{ person: 'qq:41', room: 'g', seq: 3, replyId: 'reply', at: 2 }]
  for (const seq of [2, 3]) {
    const single = absorb(state, 'chat', { seq, feedback: welcome }, speakers)
    const batch = absorb(state, 'chat', { reactions: [{ seq, ...welcome }] }, speakers)
    expect(single.responses).toEqual(batch.responses)
    expect(single.responses?.[0]?.signal).toBe(seq === 3 ? '欢迎' : undefined)
  }
  expect(absorb(state, 'chat', { feedback: welcome }, speakers).responses?.[0]?.signal).toBe('欢迎')
})

it('accepts exact platform quotes at second precision only for the correct chat and recipient', () => {
  const state = recover()
  contact(state, { id: 'sent', messageId: 'platform', refIdx: 'idx', person: 'p', room: 'g', at: 1999, text: 'hi' })
  const speaker = { person: 'p', room: 'g', quoteId: 'platform', at: 1000, replyId: 'reply' }
  const reply = (author: Partial<typeof speaker>) => absorb(state, 'chat', { feedback: welcome }, [{ ...speaker, ...author }])
  for (const quoteId of ['platform', 'idx']) {
    expect(perspective(state, [{ ...speaker, quoteId }])[0]?.pending).toHaveLength(1)
    expect(reply({ quoteId }).responses?.[0]?.signal).toBe('欢迎')
  }
  for (const wrong of [{ at: 0 }, { at: 1998 }, { quoteId: '' }, { quoteId: 'other' }, { room: 'h' }, { person: 'q' }]) {
    expect(perspective(state, [{ ...speaker, ...wrong }])[0]?.pending).toEqual([])
    expect(reply(wrong).responses?.[0]?.signal).toBe('待回应')
  }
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
