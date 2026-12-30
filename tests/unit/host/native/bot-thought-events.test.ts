import { expect, it } from 'vitest'
import { consumeEvents, eventDeadline, recordEvents } from '../../../../src/main/bots/autonomy/events'
import { recordDissonance } from '../../../../src/main/bots/evolution/dissonance'
import { reviseGoal, settleGoal } from '../../../../src/main/bots/evolution/goals'
import { experience, recover } from '../../../../src/main/bots/evolution/rhythm'
import { learnFeedback, recordAction } from '../../../../src/main/bots/feedback/responses'
import { recordMotive } from '../../../../src/main/bots/thinking/motives'
import { messageSource } from '../../../../src/main/bots/thinking/topic'
import { toolMind } from '../../../../src/shared/bots'

const minute = 60_000, start = 1_800_000_000_000
const mind = { ...toolMind, people: true, awareness: true }

it('requires established chat interest or a new message-backed concern and keeps only categories', () => {
  const topic = '私密主题', person = '私密身份'
  const first = experience(undefined, 'chat', { topic, id: messageSource('1') }, undefined, start)
  recordEvents(undefined, first, 'chat', mind)
  expect(eventDeadline(first)).toBeUndefined()
  const next = experience(first, 'chat', { topic, id: messageSource('2') }, undefined, start + minute)
  recordMotive(next.topics, { kind: '跟进', topic, person }, { messageId: '2' })
  recordEvents(first, next, 'chat', mind)
  expect(eventDeadline(next)).toEqual({ at: start + 11 * minute, reason: '新挂念' })
  expect(JSON.stringify(next.events)).not.toMatch(/私密|message:/)
  const observed = recover(next, start + 11 * minute)
  const current = recover(observed, start + 20 * minute)
  recordEvents(observed, current, 'chat', mind)
  consumeEvents(current, observed)
  expect(eventDeadline(current)).toEqual({ at: start + 16 * minute, reason: '兴趣形成' })
})

it('coalesces without postponing and keeps a new event of the same kind across a review', () => {
  const add = (old: ReturnType<typeof recover>, topic: string, at: number) => {
    const next = experience(old, 'chat', undefined, undefined, at)
    recordMotive(next.topics, { topic, kind: '探索' }, { messageId: topic })
    recordEvents(old, next, 'chat', mind)
    return next
  }
  const first = add(recover(undefined, start), '甲', start)
  const observed = add(first, '乙', start + 10 * minute)
  expect(eventDeadline(observed)?.at).toBe(observed.at)
  const current = add(observed, '丙', observed.at)
  consumeEvents(current, observed)
  expect(eventDeadline(current)?.at).toBe(start + 20 * minute)
  const due = recover(current, start + 20 * minute)
  consumeEvents(due, due)
  expect(eventDeadline(due)).toBeUndefined()
})

it('uses the first attributed response gap, honors mind switches and avoids thought feedback loops', () => {
  const prior = recover(undefined, start)
  prior.responses = recordAction([], 'user', '约定', '提醒', 'sent', start, undefined, '欢迎')
  recordEvents(undefined, prior, 'chat', mind)
  expect(eventDeadline(prior)).toBeUndefined()
  const next = recover(prior, start + minute)
  next.responses = learnFeedback(prior.responses, 'user', 'reply', { id: 'sent', signal: '暂缓' }, next.at)
  recordDissonance(next, { expected: '先核实', actual: '先行动' }, next.at)
  for (const event of ['read', 'rest', 'thought', 'tool'] as const) recordEvents(prior, next, event, mind)
  recordEvents(prior, next, 'chat', toolMind)
  expect(eventDeadline(next)).toBeUndefined()
  recordEvents(prior, next, 'chat', mind)
  const due = recover(next, start + 10 * minute)
  expect(eventDeadline(due)?.reason).toBe('回应落差、认知冲突')
  consumeEvents(due, due)
  const later = recover(due, due.at + minute)
  later.responses = learnFeedback(due.responses, 'user', 'reply2', { id: 'sent', signal: '拒绝' }, later.at)
  recordEvents(due, later, 'chat', mind)
  expect(eventDeadline(later)).toBeUndefined()
})

it('reviews a completed wake with a remaining goal gap only on settlement', () => {
  const prior = recover(undefined, start)
  const goal = reviseGoal(prior, { operation: 'create', intent: '学习', priority: 3, reviewSeconds: 60,
    stages: [{ title: '练习', criterion: '完成三题' }] }, start)!
  goal.scheduled = 'plan'
  const next = recover(prior, start + minute)
  settleGoal(next, { id: 'plan', status: 'completed', summary: '完成一题', assessment: { met: false, gap: '还有两题' } }, next.at)
  recordEvents(prior, next, 'wake', mind)
  expect(eventDeadline(next)?.reason).toBe('执行差距')
  const due = recover(next, start + 10 * minute)
  consumeEvents(due, due)
  const later = recover(due, due.at + minute)
  recordEvents(due, later, 'wake', mind)
  expect(eventDeadline(later)).toBeUndefined()
})
