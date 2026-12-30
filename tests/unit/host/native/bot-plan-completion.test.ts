import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import { expect, it, vi } from 'vitest'
import { WakeSchedule, wakeDefaults } from '../../../../src/main/bots/autonomy/wakeup'
import { wakeContext } from '../../../../src/main/bots/autonomy/wake'
import { planReceipt, reviewPlans } from '../../../../src/main/bots/feedback/plans'
import { historyPage } from '../../../../src/main/bots/operation-history'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { reflectionState } from '../../../../src/main/bots/evolution/state'
import { reviseGoal } from '../../../../src/main/bots/evolution/goals'
import { wakeupTool } from '../../../../src/main/bots/action/wakeup-tool'
import type { BotChannel } from '../../../../src/shared/bots'

function branch(failed = false, name = 'write', at = Date.now()) {
  return [
    { role: 'assistant', stopReason: 'toolUse', content: [{ type: 'toolCall', id: 'a', name, arguments: { path: '/map' } }] },
    { role: 'toolResult', toolCallId: 'a', toolName: name, isError: failed, content: [{ type: 'text', text: '清单已写入 /map' }] }
  ].map(message => ({ type: 'message', timestamp: new Date(at).toISOString(), message })) as SessionEntry[]
}

it('matches actual results to the planned file, excluding failed calls, older results and scheduling', () => {
  const plan = { id: 'p', intent: '星图', at: Date.now() + 10000, updatedAt: Date.now() }
  const review = { id: 'p', tool: 'write', target: '/map' }
  expect(planReceipt(plan, review, branch(), true)?.evidence).toContain('/map')
  expect(planReceipt(plan, review, branch(true), true)).toBeUndefined()
  expect(planReceipt(plan, { ...review, target: '/other' }, branch(), true)).toBeUndefined()
  expect(planReceipt(plan, review, branch(false, 'write', 1), true)).toBeUndefined()
  expect(planReceipt(plan, { ...review, evidence: '清单', tool: 'oneiron_wakeup' }, branch(false, 'oneiron_wakeup'))).toBeUndefined()
})

it('keeps partial work, settles only the linked stage once across restart, and retires the timer', async () => {
  const home = await mkdtemp(join(tmpdir(), 'oneiron-plan-'))
  vi.useFakeTimers()
  const fire = vi.fn(async () => 'failed')
  const schedule = new WakeSchedule(home, fire)
  const call: BotChannel = async op => {
    if (op.action === 'wakeup') return schedule.update(op.edit)
  }
  try {
    schedule.activate(true)
    await schedule.update(undefined, { ...wakeDefaults, enabled: true })
    const { plans: [plan] } = await schedule.update({ operation: 'schedule', intent: '清点', seconds: 30 })
    const id = plan!.id
    const rhythm = recover()
    const goal = reviseGoal(rhythm, { operation: 'create', intent: '星图', priority: 3, reviewSeconds: 60,
      stages: [{ title: '清点', criterion: '清单已写入' }, { title: '核验', criterion: '已核验' }] }, Date.now())!
    goal.scheduled = id
    await writeFile(join(home, 'reflection.json'), JSON.stringify({ rhythm, recent: [] }))
    const evidence = '清单已写入'
    await reviewPlans(call, [plan!], [{ id, tool: 'write', evidence, progress: '还差核对' }], branch())
    const { plans, next } = await schedule.read()
    expect(next?.at).toBe(plan!.at)
    expect(wakeContext(home, next!).intent).toContain('还差核对')
    await reviewPlans(call, plans, [{ id, evidence: '核验已完成' }], [], true, '尚待核验')
    expect((await schedule.read()).next?.id).toBe(id)
    await reviewPlans(call, plans, [{ id, stageMet: true, tool: 'write', evidence }], branch())
    expect((await schedule.read()).next).toBeUndefined()
    const open = () => reflectionState(home, call)
    const state = open()
    await state.update('read', {})
    const result = (await open().read()).rhythm!
    expect(result.goals?.[0]).toMatchObject({ status: 'active', index: 1, progress: { planId: id, summary: evidence } })
    expect(result.affect!.satisfaction).toBeGreaterThan(rhythm.affect.satisfaction)
    await state.update('read', {})
    expect((await open().read()).rhythm!.affect).toEqual(result.affect)
    await vi.advanceTimersByTimeAsync(31000)
    expect(fire).not.toHaveBeenCalled()
    expect(historyPage(home, 'wakeup', 0, 10).items).toMatchObject([{ resolution: 'early', planId: id }])
  } finally { await schedule.shutdown(); vi.useRealTimers(); await rm(home, { recursive: true }) }
})

it('distinguishes explicit completion from cancellation and requires an actual matching receipt', async () => {
  const home = await mkdtemp(join(tmpdir(), 'oneiron-complete-'))
  const schedule = new WakeSchedule(home, async () => 'busy')
  try {
    schedule.activate(true)
    await schedule.update(undefined, { ...wakeDefaults, enabled: true })
    const { next } = await schedule.update({ operation: 'schedule', intent: '清点', seconds: 90 })
    const id = next!.id
    const tool = wakeupTool(async op => op.action === 'wakeup' && schedule.update(op.edit), () => true)
    const complete = (evidence: string) => tool.execute('x', { operation: 'complete', id, tool: 'write', evidence },
      undefined, undefined, { sessionManager: { getBranch: () => branch() } } as any)
    await expect(complete('凭空捏造')).rejects.toThrow()
    await complete('清单已写入')
    const other = await schedule.update({ operation: 'schedule', intent: '第二项', seconds: 60 })
    await schedule.update({ operation: 'cancel', id: other.next!.id })
    expect(historyPage(home, 'wakeup', 0, 10).items.map(item => item.resolution)).toEqual(['cancelled', 'early'])
  } finally { await schedule.shutdown(); await rm(home, { recursive: true }) }
})
