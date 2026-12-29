import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { goalActivity, dueGoal } from '../../../../src/main/bots/autonomy/goal-schedule'
import { reviseGoal } from '../../../../src/main/bots/evolution/goals'
import type { LongTermState } from '../../../../src/main/bots/thinking/long-term'
import { thoughtDefaults, toolMind } from '../../../../src/shared/bots'

const proposal = { operation: 'create', intent: '整理星图', priority: 3, reviewSeconds: 60,
  stages: [{ title: '清点', criterion: '有完整清单', strategy: '核对目录' }, { title: '分类', criterion: '分组完毕' }] }

it('reviews eligible goals in priority order and avoids scheduling a superseded stage', () => {
  const state: LongTermState = {}
  const first = reviseGoal(state, proposal, 1)!
  const high = reviseGoal(state, { ...proposal, intent: '交付报告', priority: 5 }, 2)!
  expect(dueGoal(state, 60000)).toBeUndefined()
  expect(dueGoal(state, 60002)).toBe(high)
  expect(goalActivity(high, first.id, undefined)).toBe(false)
  expect(goalActivity(high, high.id, { operation: 'pause' })).toBe(false)
  high.scheduled = 'pending'
  expect(dueGoal(state, 60002)).toBe(first)
})

it('keeps private goals through restart and advances only the stage behind the confirmed wake', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-goals-'))
  const now = Date.now(), clock = vi.spyOn(Date, 'now').mockReturnValue(now)
  try {
    const open = () => botState(root, async op => {
      if (op.action === 'reflect') return []
      if (op.action === 'cognition') return { revision: 0, character: [], strategy: [], social: [] }
      throw new Error(op.action)
    }, () => 0)
    const user = { person: 'user', replyId: 'a' }, group = { ...user, room: 'g' }
    const agent = open()
    await agent.observe('chat', { goal: proposal }, [group])
    expect((await agent.outlook([[user]])).goals).toBeUndefined()
    await agent.observe('chat', { goal: proposal }, [user], [], undefined, '帮我长期整理星图')
    const state = open()
    expect((await state.outlook([[group]])).goals).toBeUndefined()
    const goal = (await state.outlook([[user]])).goals![0]!
    const schedule = vi.fn(async () => {
      await writeFile(join(root, 'wakeup.json'), JSON.stringify({ plans: [{ id: 'wake', at: now + 90000, intent: '清点' }] }))
      return 'wake'
    })
    const review = () => state.review(async (role, _, input) => {
      if (role === 'decision') {
        expect(input).toMatchObject({ dueGoal: { id: goal.id } })
        return JSON.stringify({ speak: false, activity: { goalId: goal.id, intent: '清点', seconds: 30 } })
      }
      return '{}'
    }, true, vi.fn(), () => true, toolMind, undefined, thoughtDefaults, now, { plans: [], schedule })
    await review()
    expect(schedule).not.toHaveBeenCalled()
    clock.mockReturnValue(now + 60000)
    await review()
    await review()
    expect(schedule).toHaveBeenCalledTimes(1)
    expect((await open().status('wake')).activeGoal?.id).toBe(goal.id)
    await state.observe('wake', undefined, [], [], { id: 'wake', status: 'completed', summary: '已有完整清单',
      assessment: { evidence: '完整清单', met: true, effective: true } })
    expect((await open().outlook([[user]])).goals?.[0]).toMatchObject({
      index: 1, status: 'active', assessment: { met: true, effective: true }
    })
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})
