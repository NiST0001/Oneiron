import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { affect } from '../../../../src/main/bots/evolution/affect'
import { absorb, contact, perspective, rememberAccounts, responses } from '../../../../src/main/bots/thinking/psyche'
import { memoryTopic, type Topic } from '../../../../src/main/bots/thinking/topic'
import { ageTopics, importTopics, interestsOf, relatedTopics, topicMemories, urgesOf } from '../../../../src/main/bots/thinking/topic-state'
import { experience, recover, thoughtPlan } from '../../../../src/main/bots/evolution/rhythm'
import { botReflectionIdleDelay } from '../../../../src/main/bots/autonomy/reflection-cycle'
import { motives, continuation, reconcile, signals, recordMotive } from '../../../../src/main/bots/thinking/motives'
import { botState, thoughtStatus } from '../../../../src/main/bots/evolution/reflection'
import { thoughtDefaults, toolMind } from '../../../../src/shared/bots'

const hour = 3600_000
const noon = new Date(2026, 4, 9, 12).getTime()
const fact = { id: 'a', revision: 1, weight: 60, confidence: 90, content: '旅行计划' }
const proposal = { topic: '旅行', memoryId: 'a', kind: '跟进' as const }

it('retains competing drives, requires source identity and keeps scheduled topics until resolution', () => {
  const topics: Topic[] = []
  for (const kind of motives) recordMotive(topics, { ...proposal, kind }, { facts: [fact] })
  expect(topics).toHaveLength(1)
  const all = urgesOf(topics)
  expect(all).toHaveLength(6)
  recordMotive(topics, { ...proposal, memoryId: 'missing' }, { facts: [fact] })
  expect(urgesOf(topics)).toEqual(all)
  recordMotive(topics, { ...proposal, topic: '远行安排', sameAs: '旅行' }, { facts: [fact] })
  const joined = urgesOf(topics)
  expect(joined).toHaveLength(all.length)
  expect(joined[0]?.topic).toBe('旅行')
  expect(joined[0]?.strength).toBeCloseTo(53.76)
  const next = ageTopics(topics, 24)
  recordMotive(next, proposal, { facts: [fact] })
  expect(urgesOf(next)[0]!.kind).toBe('跟进')
  expect(urgesOf(next)[0]!.strength).toBeGreaterThan(32)
  const planned = ageTopics(next, 0)
  recordMotive(planned, proposal, { facts: [fact], scheduled: 'plan' })
  expect(urgesOf(planned)[0]?.scheduled).toBe('plan')
  recordMotive(next, { ...proposal, resolved: true }, { facts: [fact] })
  expect(urgesOf(next)).toHaveLength(5)
  expect(ageTopics(next, 24 * 60)).toEqual([])
})

it('links recalled topics to their sources and reconciles only missing wake plans', () => {
  const first = experience(undefined, 'thought', memoryTopic([fact], proposal), undefined, noon)
  const alias = { ...proposal, sameAs: '旅行', topic: '远行' }
  const next = experience(first, 'thought', memoryTopic([fact], alias), undefined, noon)
  expect(interestsOf(next.topics)).toMatchObject([{ topic: '旅行', sources: ['a'], strength: 15 }])
  recordMotive(next.topics, { ...proposal, room: 'one' }, { facts: [fact], scheduled: 'p1' })
  recordMotive(next.topics, { ...alias, room: 'two' }, { facts: [fact], scheduled: 'p2' })
  expect(next.topics).toHaveLength(1)
  expect(urgesOf(next.topics).map(item => item.room)).toEqual(['one', 'two'])
  expect(relatedTopics(next.topics, [fact])).toEqual(new Set(next.topics))
  const items = next.topics[0]!.motives
  expect(items.map(item => item.scheduled)).toEqual(['p1', 'p2'])
  reconcile(items, [{ id: 'p2' }])
  expect(items.map(item => item.scheduled)).toEqual([undefined, 'p2'])
})

it('shares recalled memories without counting motives as interest evidence or using messages as anchors', () => {
  const event = { interest: '旅行', motive: { ...proposal, topic: '远行', sameAs: '旅行' } }
  const state = absorb(undefined, 'chat', event, [{ person: 'user', replyId: 'a' }])
  recordMotive(state.topics, proposal, { facts: [fact] })
  expect(state.topics).toHaveLength(1)
  expect(state.topics[0]?.interest?.sources).toEqual(['message:a'])
  const replay = absorb(state, 'chat', event, [{ person: 'user', replyId: 'a' }])
  expect(urgesOf(replay.topics, true).find(m => m.person === 'user')?.strength).toBeCloseTo(32)
  expect(urgesOf(replay.topics, true).find(m => m.person === 'user')?.topic).toBe('远行')
  expect(topicMemories(state.topics[0]!)).toEqual(['a'])
  const next = experience(state, 'thought', memoryTopic([fact], proposal))
  expect(next.topics[0]?.interest?.sources).toEqual(['message:a', 'a'])
  expect(topicMemories(next.topics[0]!)).toEqual(['a'])
  expect(ageTopics(next.topics, 30 * 24)[0]?.interest?.strength).toBeCloseTo(15.15)
})

it('keeps interrupted plans linked through manual rescheduling and releases cancelled ones without a review', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-motive-'))
  try {
    const state = botState(root, async () => undefined)
    const rhythm = recover()
    recordMotive(rhythm.topics, proposal, { facts: [fact], scheduled: 'first' })
    await writeFile(join(root, 'reflection.json'), JSON.stringify({ rhythm, recent: [] }))
    const plans = (plans: object[]) => writeFile(join(root, 'wakeup.json'), JSON.stringify({ plans }))
    await plans([{ id: 'first', interrupted: true }])
    await state.observe('wake', undefined, [], [], { id: 'first', status: 'failed' })
    expect((await state.status()).urges[0]).toMatchObject({ scheduled: 'first', outcome: 'failed' })
    await plans([{ id: 'retry', previousId: 'first' }])
    expect((await thoughtStatus(root)).urges[0]?.scheduled).toBe('retry')
    await state.observe('tool')
    await plans([])
    expect((await state.status()).urges[0]?.scheduled).toBeUndefined()
    await state.observe('chat')
    expect((await thoughtStatus(root)).urges[0]?.topic).toBe(proposal.topic)
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('matches topic names and aliases consistently, retaining every verified memory once', () => {
  const trip = { ...proposal, topic: ' Road   Trip ' }
  const other = { ...fact, id: 'b' }
  const alias = { ...proposal, sameAs: ' ROAD\ttrip ', memoryId: other.id }
  const first = experience(undefined, 'thought', memoryTopic([fact], trip), undefined, noon)
  const next = experience(first, 'thought', memoryTopic([other], alias), undefined, noon)
  expect(interestsOf(next.topics)).toMatchObject([{ topic: 'Road Trip', sources: ['a', 'b'] }])
  const legacy = { kind: trip.kind, topic: 'Road Trip', memoryId: 'a', strength: 30 }
  const topics = importTopics({ urges: [legacy] })
  recordMotive(topics, alias, { facts: [other] })
  recordMotive(topics, { ...trip, topic: 'road TRIP' }, { facts: [fact] })
  expect(urgesOf(topics)).toMatchObject([{ topic: 'Road Trip', sources: ['a', 'b'] }])
  for (const source of [fact, other]) expect(relatedTopics(topics, [source]).size).toBe(1)
  recordMotive(topics, { ...proposal, continueCurrent: true, memoryId: 'c' },
    { facts: [{ ...fact, id: 'c' }], active: urgesOf(topics)[0] })
  expect(urgesOf(topics)).toMatchObject([{ topic: 'Road Trip', sources: ['a', 'b', 'c'] }])
  expect(topicMemories(topics[0]!)).toEqual(['a', 'b', 'c'])
})

it('keeps the active thread scoped and preserves a scheduled match until the plan ends', () => {
  const personal = { ...proposal, person: 'user', room: 'g' }
  const topics: Topic[] = []
  recordMotive(topics, personal, { facts: [fact], scheduled: 'p' })
  const active = urgesOf(topics)[0]!
  for (const change of [{ person: 'other' }, { room: 'other' }, { kind: '分享' as const }]) {
    const separate = ageTopics(topics, 0)
    recordMotive(separate, { ...personal, sameAs: proposal.topic, ...change }, { facts: [fact], active })
    expect(urgesOf(separate)).toHaveLength(2)
    expect(urgesOf(separate)[0]).toEqual(active)
  }
  recordMotive(topics, proposal, { facts: [], active })
  expect(urgesOf(topics)).toEqual([active])
  const resolved = { ...personal, resolved: true }
  recordMotive(topics, resolved, { facts: [fact] })
  expect(urgesOf(topics)).toMatchObject([{ scheduled: 'p' }])
  const fresh: Topic[] = []
  recordMotive(fresh, resolved, { facts: [fact], scheduled: 'new' })
  expect(urgesOf(fresh)).toMatchObject([{ scheduled: 'new' }])
  reconcile(topics[0]!.motives, [])
  recordMotive(topics, resolved, { facts: [fact] })
  expect(topics).toEqual([])
})

it('selects a loose thread, honors rest, and keeps scheduling distinct from resolution', () => {
  const topics: Topic[] = []
  recordMotive(topics, { ...proposal, note: '还想听听旅行的事' }, { facts: [fact] })
  const items = urgesOf(topics)
  expect(continuation(items, 60, 0)?.note).toContain('旅行')
  expect(continuation(items, 60, 0.99)).toBeUndefined()
  const cues = signals(items, noon - 72 * hour, noon)
  expect(cues.contact).toBeGreaterThan(0.7)
  expect(cues.follow).toBeCloseTo(0.32)
  expect(signals([], noon, noon + 11 * hour).period).toBe('夜间')
  expect(thoughtPlan({ ...thoughtDefaults, initiative: 0 }, affect(undefined, 'read'), () => 0, 1, 0, cues).consider).toBe(false)
})

it('serializes tool and receipt updates during an in-flight review', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-overlap-'))
  try {
    const state = botState(root, async op => op.action === 'reflect' ? [fact] :
      { revision: 0, character: [], strategy: [], social: [] }, () => 0)
    await state.review(async role => {
      if (role === 'decision') await Promise.all([
        state.observe('tool'), state.recordSent({ person: 'user', id: 'sent', text: 'hi', at: Date.now() })
      ])
      return '{}'
    }, false, vi.fn(), () => true)
    const status = await thoughtStatus(root)
    expect(status.affect?.fatigue).toBeCloseTo(0, 1)
    expect(status.responses).toMatchObject([{ person: 'user' }])
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('learns an actual group reaction under the same person in private and keeps bystanders separate', () => {
  const state = recover()
  contact(state, { id: 'action', room: 'r', at: noon, text: '星云' }, { topic: '星云', behavior: '分享' })
  const speakers = ['user','bot:b'].map((person, seq) => ({person, seq, room: 'r', at: noon + 100, replyId: String(seq)}))
  const feedback = {id: 'action', signal: '欢迎'}
  expect(responses(absorb(state, 'chat', { feedback }, speakers))).toEqual([])
  const learned = absorb(state, 'chat', { feedback, seq: 0 }, speakers)
  expect(perspective(learned, [{ person: 'user', replyId: 'new' }])[0]?.history[0]?.signal).toBe('欢迎')
  expect(responses(learned)).toHaveLength(1)
  expect(perspective(learned, [{ person: 'bot:b', replyId: 'new' }])[0]?.history).toEqual([])
})

it('learns each actual group reply once and checks platform quote indexes', () => {
  const state = recover()
  const sent = { id: 'out', room: 'g', messageId: 'platform', refIdx: 'idx', text: '近况', at: noon }
  contact(state, sent)
  contact(state, sent)
  expect(state.receipts).toHaveLength(1)
  const speakers = ['idx', 'platform', 'unrelated'].map((quoteId, seq) =>
    ({ person: 'p' + seq, room: 'g', replyId: 'r' + seq, at: noon + 1, seq, quoteId }))
  const reactions = speakers.map(({seq}) => ({ seq, id: 'out', signal: seq ? '欢迎' : '拒绝' }))
  const next = absorb(state, 'chat', { reactions }, speakers)
  expect(next.responses?.map(r => [r.person, r.signal])).toEqual([['p1','欢迎'],['p0','拒绝']])
})

it('separates private receipts from group replies and resumes after a later delivery', () => {
  let state = recover()
  const who = { person: 'user', replyId: 'r', at: noon + 10 }
  const action = { topic: '星云', behavior: '分享' }
  const receipt = { id: 'first', person: 'user', at: noon, text: '仅限私聊' }
  contact(state, receipt, action)
  const feedback = { id: 'first', signal: '拒绝' }
  for (const wrong of [{ ...who, room: 'room' }, { ...who, quoteId: 'other' }]) {
    expect(JSON.stringify(perspective(state, [wrong]))).not.toContain(receipt.text)
    expect(absorb(state, 'chat', { feedback }, [wrong]).responses?.[0]?.signal).toBe('待回应')
  }
  state = absorb(state, 'chat', { feedback }, [who])
  contact(state, { ...receipt, id: 'second', at: noon + 20 }, action)
  expect(state.responses?.[0]?.signal).toBe('拒绝')
  state = absorb(state, 'chat', { feedback: { id: 'second', signal: '恢复' } }, [{ ...who, replyId: 'r2', at: noon + 30 }])
  expect(state.responses?.[0]?.signal).toBe('恢复')
})

it('remembers explicit personal accounts independently of permissions and keeps chat text scoped', () => {
  const state = recover()
  rememberAccounts(state, { add: ['12345', '67890', '44444'] }, '12345 和 67890 都是我的 QQ')
  contact(state, { id: 'private', person: 'user', at: noon, text: '仅私聊' }, { topic: '旅行' })
  const view = (person: string) => perspective(state, [{ person, replyId: 'reply', room: 'qq' }])[0]!
  expect(view('qq:12345').history).toHaveLength(1)
  expect(view('qq:67890').pending).toEqual([])
  expect(view('qq:44444').history).toEqual([])
  rememberAccounts(state, { remove: ['12345'] }, '12345 已经不用了')
  expect(view('qq:12345').history).toEqual([])
  expect(view('qq:67890').history).toHaveLength(1)
})

it('retains the last recorded progress when a later attempt is interrupted, scoped to the original plan', () => {
  const state = recover()
  recordMotive(state.topics, { ...proposal, room: 'one' }, { scheduled: 'a' })
  recordMotive(state.topics, { ...proposal, room: 'two' }, { scheduled: 'other' })
  const first = absorb(state, 'wake', undefined, [], { id: 'a', at: noon, summary: '已核对', status: 'completed', nextStep: 'b' })
  const later = absorb(first, 'wake', undefined, [], { id: 'b', status: 'aborted' })
  const items = urgesOf(later.topics)
  expect(items.find(m => m.room === 'one')).toMatchObject({ scheduled: 'b', outcome: 'aborted',
    progress: { planId: 'a', at: noon, summary: '已核对', status: 'completed' } })
  expect(items.find(m => m.room === 'two')?.progress).toBeUndefined()
})

it('keeps a personal goal across delay and continuation, then resolves it under its original person', () => {
  const state = recover()
  recordMotive(state.topics, { ...proposal, person: 'user', room: 'g' }, { scheduled: 'a' })
  state.topics = ageTopics(state.topics, 24 * 60)
  const input = { motive: { ...proposal, continueCurrent: true, resolved: true } }
  const next = absorb(state, 'wake', input, [], { id: 'a', status: 'completed', nextStep: 'b' })
  expect(urgesOf(next.topics)).toMatchObject([{ person: 'user', room: 'g', scheduled: 'b' }])
  expect(absorb(next, 'wake', input, [], { id: 'b', status: 'completed' }).topics).toEqual([])
})

it('can revisit a loose thought even without a seed, without learning imagined facts', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-thread-'))
  try {
    const state = botState(root, async op => {
      if (op.action === 'reflect') return []
      expect(op.action).toBe('cognition')
      return { revision: 0, character: [], strategy: [], social: [] }
    }, () => 0)
    await state.observe('chat', { motive: { ...proposal, note: '旅行后来怎么样了' } }, [{ person: 'user', replyId: '1' }])
    await state.review(async () => '{"thought":"想起旅行","insights":[{}]}', false, vi.fn(), () => true)
    expect((await thoughtStatus(root)).thoughts?.[0]?.continuedFrom).toBe('旅行后来怎么样了')
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('changes thought intervals without changing the scheduling limits', () => {
  expect(botReflectionIdleDelay(165, 0.5)).toBeLessThan(botReflectionIdleDelay(100, 0.5))
  expect(botReflectionIdleDelay(40, 0.5)).toBeGreaterThan(botReflectionIdleDelay(100, 0.5))
  expect(botReflectionIdleDelay(175, 0)).toBe(10 * 60_000)
  expect(botReflectionIdleDelay(35, 1)).toBe(90 * 60_000)
  expect(botReflectionIdleDelay(100, 0.5, { minMinutes: 5, maxMinutes: 45 })).toBe(25 * 60_000)
  expect(botReflectionIdleDelay(35, 0.2, { minMinutes: 3, maxMinutes: 3 })).toBe(3 * 60_000)
})

it('revisits pending motives without replaying learning and respects declined contact', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-motive-'))
  const time = vi.spyOn(Date, 'now').mockReturnValue(noon)
  try {
    const calls: string[] = []
    const state = botState(root, async op => {
      calls.push(op.action)
      if (op.action === 'reflect') return [fact]
      if (op.action === 'cognition') return { revision: 0, character: [], strategy: [], social: [] }
    }, () => 0)
    const publish = vi.fn(), schedule = vi.fn(async () => true)
    const stage = vi.fn(async () => JSON.stringify({ motive: proposal, speak: true, message: '旅行？', insights: [{}] }))
    await state.observe('wake', { contact: { topic: '旅行', behavior: '跟进' } }, [],
      [{ person: 'user', text: '旅行？', id: 'first', at: noon - hour }])
    await state.observe('chat', { feedback: { id: 'first', signal: '拒绝' } }, [{ person: 'user', replyId: 'response', at: noon }])
    const run = () => state.review(stage, true, publish, () => true, toolMind, undefined, thoughtDefaults, noon,
      { plans: [], schedule })
    await run()
    await run()
    expect(stage).toHaveBeenCalledTimes(3)
    time.mockReturnValue(noon + 7 * hour)
    await run()
    expect(stage).toHaveBeenCalledTimes(6)
    expect(calls.filter(op => op === 'learn')).toHaveLength(1)
    expect((await thoughtStatus(root)).urges[0]!.strength).toBeGreaterThan(32)
    expect(publish).not.toHaveBeenCalled()
    expect(schedule).not.toHaveBeenCalled()
  } finally { vi.restoreAllMocks(); await rm(root, { recursive: true, force: true }) }
})
