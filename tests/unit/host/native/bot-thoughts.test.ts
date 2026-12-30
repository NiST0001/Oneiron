import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { expect, it, vi } from 'vitest'
import { botState, thoughtStatus } from '../../../../src/main/bots/evolution/reflection'
import { affect } from '../../../../src/main/bots/evolution/affect'
import { thoughtDrive } from '../../../../src/main/bots/thinking/motivation'
import { recallMode, recover, thoughtPlan } from '../../../../src/main/bots/evolution/rhythm'
import { thoughtDefaults, toolMind } from '../../../../src/shared/bots'

it('accumulates independent topics, rests before recall and recovers across restarts', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-rhythm-'))
  const now = Date.now()
  const time = vi.spyOn(Date, 'now').mockReturnValue(now)
  try {
    let id = 'a', revision = 0
    const agent = () => botState(root, async op => {
      if (op.action === 'reflect') return [{ id, revision: ++revision, content: '观测星云' }]
      if (op.action === 'cognition') return { revision: 0, social: [], character: [], strategy: [] }
    }, () => 0)
    const review = () => agent().review(async () =>
      JSON.stringify({ interest: { topic: id === 'a' ? '天体观测' : '仰望夜空', memoryId: id,
        sameAs: id === 'b' ? '天体观测' : undefined } }), false, vi.fn(), () => true)
    await review()
    await review()
    expect((await thoughtStatus(root)).interests).toEqual([])
    id = 'b'
    await review()
    expect(await thoughtStatus(root)).toMatchObject({ fatigue: 0, interests: [{ topic: '天体观测', strength: 30 }] })
    const path = join(root, 'reflection.json')
    const saved = JSON.parse(await readFile(path, 'utf8'))
    saved.rhythm.affect.fatigue = 44
    await writeFile(path, JSON.stringify(saved))
    expect((await thoughtStatus(root)).fatigue).toBe(44)
    expect(await review()).toBe('rest')
    expect((await thoughtStatus(root)).fatigue).toBe(32)
    expect(revision).toBe(3)
    time.mockReturnValue(now + 24 * 3600_000)
    expect((await thoughtStatus(root)).fatigue).toBe(0)
    await review()
    expect(revision).toBe(4)
    time.mockReturnValue(now + 30 * 86400_000)
    expect((await thoughtStatus(root)).interests).toEqual([{ topic: '天体观测', strength: 15 }])
  } finally { vi.restoreAllMocks(); await rm(root, { recursive: true, force: true }) }
})

it('draws for continuation and rest before planning with the same recovered readings', () => {
  const now = new Date(2026, 1, 1, 12).getTime()
  const current = recover(undefined, now)
  current.affect.fatigue = 69.6
  current.topics = [{ topic: '观测', motives: [{ kind: '探索', strength: 80, note: '再看看' }] }]
  const draws = [0, 0.5, 0, 0, 0.35, 1]
  const next = thoughtDrive(current, thoughtDefaults, () => draws.shift()!)
  expect(next.thread?.topic).toBe('观测')
  expect(next.drive).toMatchObject({ fatigue: 70, pace: 115 })
  expect(next.rest()).toBe(false)
  expect(draws).toHaveLength(4)
  expect(next.plan(now)).toMatchObject({ direction: '回忆经历', consider: true, moodShift: 25, cues: { curiosity: 0.8 } })
  expect(draws).toHaveLength(0)
})

it('mixes starting points and uses the semantic social drive', () => {
  const modes = Array.from({ length: 100 }, (_, i) => recallMode(thoughtDefaults, '平静', (i + 0.5) / 100))
  expect(['weight','recent','mood','neglected','random'].map(key => modes.filter(x => x === key).length)).toEqual([35,25,15,15,10])
  const consider = (value: number) => thoughtPlan(thoughtDefaults, { ...affect(undefined, 'read'), social: 50 + 50 * value }, () => 0.6).consider
  expect(consider(1)).toBe(true)
  expect(consider(-1)).toBe(false)
})

it.each([
  [true, true, false, true], [false, true, false, false], [true, false, false, false], [true, true, true, false]
])('hands a thought to one wake plan only with both grants (%s, %s, speak %s)', async (proactive, enabled, speak, expected) => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-activity-'))
  try {
    const state = botState(root, async op => op.action === 'reflect'
      ? [{ id: 'm', revision: 1, content: '旅行' }] : { revision: 0, character: [], social: [], strategy: [] }, () => 0)
    const schedule = vi.fn(async () => 'w1')
    const publish = vi.fn()
    const activity = { seconds: 600, intent: '跟进旅行安排' }
    await state.review(async role => role === 'decision' ? JSON.stringify({ speak, activity,
      motive: { kind: '跟进', topic: '旅行', note: '还想听听旅行的事', memoryId: 'm' } }) : '{"message":"你好"}',
      proactive, publish, () => true, toolMind, undefined, thoughtDefaults, undefined, enabled ? { plans: [], schedule } : undefined)
    expect(schedule).toHaveBeenCalledTimes(Number(expected))
    if (expected) expect(schedule).toHaveBeenCalledWith(activity)
    expect(publish).toHaveBeenCalledTimes(Number(speak))
    const saved = JSON.parse(await readFile(join(root, 'reflection.json'), 'utf8'))
    expect(saved.thoughts[0].activity).toBe(expected ? activity.intent : undefined)
    if (expected) {
      expect((await thoughtStatus(root)).urges[0]?.scheduled).toBe('w1')
      await state.observe('wake', undefined, [], [], { id: 'w1', status: 'completed' })
      const pending = (await thoughtStatus(root)).urges[0]!
      expect(pending.scheduled).toBeUndefined()
      expect(pending.outcome).toBe('completed')
    }
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('daydreams without a model call and leaves the original memories eligible', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-rest-'))
  try {
    const draws = [0, 0.999, 0, 0, 0]
    const state = botState(root, async op => op.action === 'reflect'
      ? [{ id: 'm', revision: 1, content: '读书' }] : { revision: 0, character: [], social: [], strategy: [] },
    () => draws.shift() ?? 0)
    const publish = vi.fn()
    const stage = vi.fn(async () => '{"speak":true,"message":"想聊聊？"}')
    await state.review(stage, true, publish, () => true)
    expect(stage).not.toHaveBeenCalled()
    expect(JSON.parse(await readFile(join(root, 'reflection.json'), 'utf8')).thoughts[0].direction).toBe('发呆')
    await state.review(stage, true, publish, () => true, toolMind, undefined, { ...thoughtDefaults, initiative: 0 })
    expect(stage).toHaveBeenCalledTimes(3)
    expect(publish).not.toHaveBeenCalled()
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('stops between stages and records no speech after permission changes', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-interrupted-'))
  try {
    const state = botState(root, async op => op.action === 'reflect'
      ? [{ id: 'm', revision: 1, content: '音乐' }] : { revision: 0, character: [], social: [], strategy: [] },
    () => 0)
    let idle = true
    const interrupt = vi.fn(async () => { idle = false; return '{}' })
    const publish = vi.fn(async () => false)
    await state.review(interrupt, true, publish, () => idle)
    expect(interrupt).toHaveBeenCalledTimes(1)
    expect(publish).not.toHaveBeenCalled()
    await state.review(async () => '{"speak":true,"message":"你好"}', true, publish, () => true)
    expect(publish).toHaveBeenCalledOnce()
    const saved = JSON.parse(await readFile(join(root, 'reflection.json'), 'utf8'))
    expect(saved.thoughts[0].spoken).toBe(false)
    expect(saved.lastMessageAt).toBeNull()
  } finally { await rm(root, { recursive: true, force: true }) }
})

it.each([
  [false, true, false], [true, false, false], [true, true, true]
])('requires permission %s and decision %s before publishing', async (allowed, speak, expected) => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-thought-'))
  try {
    const state = botState(root, async op => {
      if (op.action === 'reflect') return [{ id: 'm', revision: 1, depth: 0, content: '旅行计划' }]
      if (op.action === 'cognition') return { revision: 1, character: [], social: [], strategy: [] }
    }, () => 0)
    const publish = vi.fn()
    const stage = vi.fn(async (role: string) => role === 'decision' ? JSON.stringify({ speak }) :
      JSON.stringify({ thought: '想起旅行', emotion: '期待', message: '旅行准备得怎么样了？' }))
    await state.review(stage, allowed, publish, () => true, { ...toolMind, mood: true })
    expect(publish).toHaveBeenCalledTimes(Number(expected))
    const record = JSON.parse(await readFile(join(root, 'reflection.json'), 'utf8'))
    expect(record.thoughts[0]).toMatchObject({ spoken: expected, summary: '想起旅行', memories: ['旅行计划'] })
    expect((await state.emotion()).emotion).toBe('期待')
    vi.spyOn(Date, 'now').mockReturnValue(record.lastReviewAt + 7 * 3600_000)
    expect((await state.emotion()).emotion).toBe('平静')
    await state.review(stage, allowed, publish, () => true, { ...toolMind, mood: true })
    expect(stage).toHaveBeenCalledTimes(3)
  } finally {
    vi.restoreAllMocks()
    await rm(root, { recursive: true, force: true })
  }
})
