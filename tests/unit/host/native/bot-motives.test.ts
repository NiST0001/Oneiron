import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { affect } from '../../../../src/main/bots/cognition/affect'
import { absorb, contact, perspective, responses } from '../../../../src/main/bots/cognition/psyche'
import { recover } from '../../../../src/main/bots/thoughts'
import { botReflectionIdleDelay } from '../../../../src/main/bots/cognition-reflection-schedule'
import { fadeMotives, motives, continuation, signals, updateMotives } from '../../../../src/main/bots/motives'
import { botState, thoughtStatus } from '../../../../src/main/bots/reflection'
import { thoughtPlan } from '../../../../src/main/bots/thoughts'
import { thoughtDefaults, toolMind } from '../../../../src/shared/bots'

const hour = 3600_000
const noon = new Date(2026, 4, 9, 12).getTime()
const fact = { id: 'a', revision: 1, weight: 60, confidence: 90, content: '旅行计划' }
const proposal = { topic: '旅行', memoryId: 'a', kind: '跟进' as const }

it('retains competing drives, requires source text and keeps scheduled topics until resolution', () => {
  const all = motives.reduce((rows, kind) => updateMotives(rows, { ...proposal, kind }, [fact], false), updateMotives([], undefined, [], false))
  expect(all).toHaveLength(6)
  expect(updateMotives(all, { ...proposal, topic: '游戏' }, [fact], false)).toEqual(all)
  const next = updateMotives(fadeMotives(all, 24), proposal, [fact], false)
  expect(next[0]!.kind).toBe('跟进')
  expect(next[0]!.strength).toBeGreaterThan(32)
  expect(updateMotives(next, proposal, [fact], 'plan')[0]?.scheduled).toBe('plan')
  expect(updateMotives(next, { ...proposal, resolved: true }, [fact], false)).toHaveLength(5)
  expect(fadeMotives(next, 24 * 60)).toEqual([])
})

it('selects a loose thread, honors rest, and keeps scheduling distinct from resolution', () => {
  const items = updateMotives([], { ...proposal, note: '还想听听旅行的事' }, [fact])
  expect(continuation(items, 60, 0)?.note).toContain('旅行')
  expect(continuation(items, 60, 0.99)).toBeUndefined()
  const cues = signals(items, noon - 72 * hour, noon)
  expect(cues.contact).toBeGreaterThan(0.7)
  expect(cues.follow).toBeCloseTo(0.32)
  expect(signals([], noon, noon + 11 * hour).period).toBe('夜间')
  expect(thoughtPlan({ ...thoughtDefaults, initiative: 0 }, affect(undefined, 'read'), () => 0, 1, 0, cues).consider).toBe(false)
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

it('changes thought intervals without changing the scheduling limits', () => {
  expect(botReflectionIdleDelay(165, 0.5)).toBeLessThan(botReflectionIdleDelay(100, 0.5))
  expect(botReflectionIdleDelay(40, 0.5)).toBeGreaterThan(botReflectionIdleDelay(100, 0.5))
  expect(botReflectionIdleDelay(175, 0)).toBe(10 * 60_000)
  expect(botReflectionIdleDelay(35, 1)).toBe(8 * hour)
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
