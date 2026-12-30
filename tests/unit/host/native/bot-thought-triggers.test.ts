import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { toolMind } from '../../../../src/shared/bots'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { reflectionTiming, thoughtStatus } from '../../../../src/main/bots/evolution/state'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { thoughtTriggers } from '../../../../src/main/bots/autonomy/triggers'
import { reviseGoal } from '../../../../src/main/bots/evolution/goals'

const minute = 60_000

it('lets a plan preempt a psychological deadline, then restores the need when the plan is bound', () => {
  const saved = recover(undefined, Date.now())
  saved.affect.curiosity = 100
  const need = thoughtTriggers(saved).dueAt!
  expect(need).toBeGreaterThan(saved.at)
  const goal = reviseGoal(saved, { operation: 'create', priority: 3, reviewSeconds: 60, intent: '整理资料',
    stages: [{ title: '清点', criterion: '列出清单' }] }, saved.at)!
  expect(thoughtTriggers(saved).dueAt).toBe(saved.at + minute)
  goal.scheduled = 'plan'
  expect(thoughtTriggers(saved, need)).toMatchObject({ dueAt: need, need: expect.stringContaining('好奇') })
})

it('combines personal cues in one quiet review, keeps them private and consumes each occurrence once', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-cues-'))
  const local = (day: number, hour = 9) => new Date(2026, 0, day, hour).getTime()
  const clock = vi.spyOn(Date, 'now').mockReturnValue(local(5))
  const mind = { ...toolMind, people: true }
  const open = () => botState(root, async op => {
    if (op.action === 'reflect') return []
    if (op.action === 'cognition') return { revision: 0, social: [], character: [], strategy: [] }
    throw new Error(op.action)
  }, () => 0, () => mind)
  try {
    const state = open()
    const quote = '8 号上午九点要复盘'
    for (const day of [5, 6, 7]) {
      clock.mockReturnValue(local(day, 10))
      await state.observe('chat', { habit: '一起读书', occasion: {
        operation: 'set', date: '2026-01-08', label: '复盘', time: '09:00', quote
      } }, [{ person: 'user', replyId: String(day), at: local(day) }], [], undefined, quote)
    }
    const room = [{ person: 'bot:other', replyId: 'room', room: 'one' }]
    const outsider = (await open().outlook([room]))
    expect(outsider).not.toHaveProperty('occasions')
    expect(outsider).not.toHaveProperty('habits')
    expect((await reflectionTiming(root)).dueAt).toBe(local(8))
    clock.mockReturnValue(local(8))
    const stage = vi.fn(async (role: string, _: string, input: object) => {
      if (role === 'decision') expect(input).toMatchObject({ idea: { opportunities: [
        expect.stringContaining('复盘'), expect.stringContaining('一起读书')
      ] } })
      return role === 'decision' ? '{"activity":{"mode":"silent"}}' : '{"thought":"想起来了"}'
    })
    await open().review(stage, false, vi.fn(), () => true, mind)
    expect(stage).toHaveBeenCalledTimes(3)
    expect((await thoughtStatus(root)).thoughts?.[0]?.source).toContain('时间节点、行为习惯')
    const next = (await reflectionTiming(root)).dueAt!
    expect(next).toBeGreaterThan(local(8))
    clock.mockReturnValue(local(9, 12))
    expect((await reflectionTiming(root, false)).dueAt!).toBeGreaterThan((await reflectionTiming(root, true)).dueAt!)
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})

it.each(['心理需求', '事件'])('reopens committed %s and consumes it after quiet reflection without new memory', async kind => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-trigger-'))
  const now = Date.now(), clock = vi.spyOn(Date, 'now').mockReturnValue(now)
  try {
    const notify = vi.fn(async () => { await reflectionTiming(root) })
    const open = () => botState(root, async op => {
      if (op.action === 'reflect') return []
      if (op.action === 'cognition') return { revision: 0, social: [], character: [], strategy: [] }
      throw new Error(op.action)
    }, () => 0, undefined, notify)
    if (kind === '心理需求') {
      const rhythm = recover()
      rhythm.affect.curiosity = 100
      await writeFile(join(root, 'reflection.json'), JSON.stringify({ rhythm, recent: [] }))
    } else {
      await open().observe('chat', { motive: { topic: '图书', kind: '跟进', note: '想看看后续' } },
        [{ person: 'user', replyId: 'msg' }], [], undefined, '来信')
      expect(notify).toHaveBeenCalledOnce()
    }
    const due = (await reflectionTiming(root)).dueAt!
    expect(due).toBeGreaterThan(now)
    clock.mockReturnValue(due)
    const publish = vi.fn()
    await open().review(async role => role === 'decision' ? '{"speak":true}' : '{"thought":"记下来","message":"你好"}',
      false, publish, () => true)
    expect((await thoughtStatus(root)).thoughts?.[0]?.source).toContain(kind)
    expect(publish).not.toHaveBeenCalled()
    expect((await reflectionTiming(root)).dueAt ?? Infinity).toBeGreaterThan(due)
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})
