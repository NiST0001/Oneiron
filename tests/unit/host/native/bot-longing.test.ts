import { expect, it } from 'vitest'
import { longingCues, noteLonging, reviewLonging } from '../../../../src/main/bots/evolution/longing'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { learnFeedback, recordAction } from '../../../../src/main/bots/feedback/responses'
import { recordMotive } from '../../../../src/main/bots/thinking/motives'

const day = 86_400_000
const speaker = (at: number, room = 'g') => ({ person: 'qq:41', room, at, replyId: `${room}:${at}` })

it('counts spaced encounters, holds a deadline until review and ignores stale reviews and replayed messages', () => {
  const state = recover(undefined, day)
  noteLonging(state, [speaker(0), speaker(1), speaker(1)], [])
  expect(longingCues(state, day)).toEqual([])
  noteLonging(state, [speaker(day)], [])
  const first = longingCues(state, day)[0]!
  expect(first.at).toBeGreaterThan(day)
  expect(longingCues(recover(state, first.at + day), first.at + day)).toEqual([first])
  reviewLonging(state, first)
  noteLonging(state, [speaker(1), speaker(day)], [])
  expect(longingCues(state, first.at + day)).toEqual([])
  noteLonging(state, [speaker(first.at + day)], [])
  reviewLonging(state, first)
  const next = longingCues(state, first.at + day)[0]!
  expect(next.key).not.toBe(first.key)
  expect(next.at).toBeGreaterThan(first.at + day)
})

it('uses only local concerns and feedback for timing and consumes only the confirmed destination', () => {
  const state = recover(undefined, day)
  recordMotive(state.topics, { ...speaker(0), kind: '关系', topic: '私密话题', note: '原文' }, {})
  const sent = { person: 'qq:41', room: 'h', id: 'sent', at: 1, text: '私密消息' }
  const pending = recordAction([], sent.person, '私密话题', '分享', sent.id, sent.at, sent.room)
  state.responses = learnFeedback(pending, sent.person, 'reply', { id: sent.id, signal: '欢迎' }, day)
  for (const room of ['g', 'h', 'other']) noteLonging(state, [speaker(0, room), speaker(day, room)], [])
  const [concern, welcome, other] = longingCues(state, day)
  expect(concern!.at).toBeLessThan(other!.at)
  expect(welcome!.at).toBeLessThan(other!.at)
  expect(JSON.stringify([concern, welcome])).not.toMatch(/私密|原文|other/)
  noteLonging(state, [], [{ ...sent, id: 'next', at: 2 * day }])
  expect(longingCues(state, 2 * day)).toEqual([concern, other])
})

it('shares contact limits across aliases without sharing chat content', () => {
  const state = recover(undefined, day)
  state.myQQ = ['qq:41']
  noteLonging(state, [speaker(0), speaker(day)], [])
  const cue = longingCues(state, day)[0]!
  state.responses = recordAction([], 'user', '私密话题', '分享', 'post', cue.at)
  expect(longingCues(state, cue.at)).toEqual([{ ...cue, at: cue.at + day }])
  state.responses = learnFeedback(state.responses, 'user', 'stop', { id: 'post', signal: '拒绝' }, cue.at + 1)
  expect(longingCues(state, cue.at + 30 * day)).toEqual([])
  state.responses = learnFeedback(state.responses, 'user', 'resume', { id: 'post', signal: '恢复' }, cue.at + 31 * day)
  expect(longingCues(state, cue.at + 31 * day)).toEqual([cue])
})
