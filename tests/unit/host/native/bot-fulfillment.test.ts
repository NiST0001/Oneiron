import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { reflectionState } from '../../../../src/main/bots/evolution/state'
import { reviseGoal } from '../../../../src/main/bots/evolution/goals'
import { observePrivateTurn } from '../../../../src/main/bots/feedback/private'
import { BotTurn } from '../../../../src/main/bots/runtime/turn'
import { ONEIRON_TOOLS } from '../../../../src/shared/capabilities'
import { advanceMotives, settleMotives } from '../../../../src/main/bots/feedback/fulfillment'
import { thoughtTriggers, thoughtMotives } from '../../../../src/main/bots/autonomy/triggers'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { addFeeling } from '../../../../src/main/bots/evolution/feelings'

const mind = { people: true, mood: true }
const at = 86_400_000
const needs = { sharing: 1, social: 1, curiosity: 1, focus: 1, satisfaction: 1 }
const input = { fulfill: { curiosity: 'read', focus: 'read', sharing: '星星正在升起' } }
function loaded() {
  const state = recover(undefined, at)
  Object.assign(state.affect, { sharing: 90, social: 90, curiosity: 90, focus: 90, satisfaction: 0 })
  return { ...state, needs: { ...needs } }
}

it('competes among due motives, keeps occurrence keys local and preserves pressure through a quiet review', () => {
  const saved = loaded()
  saved.events = [{ reason: '新挂念', at: at - 60 * 60_000, latest: at - 60 * 60_000, count: 1 }]
  const result = thoughtTriggers(saved, at)
  expect(result.direction).toBe('回顾近期变化')
  expect(result.motives.filter(m => m.kind === 'need')).toHaveLength(5)
  const shown = thoughtMotives(result, undefined, { topic: '星星', strength: 90 })
  expect(shown.at(-1)?.kind).toBe('interest')
  expect(shown.some(m => 'key' in m)).toBe(false)
  const next = recover(saved, at)
  advanceMotives(saved, next, { observed: saved, seen: result.cues })
  expect(next.needs).toEqual(needs)
  expect(next.events).toBeUndefined()
  expect(thoughtTriggers(next, at).dueAt).toBeGreaterThan(at)
})

it('settles several needs and emotional relief together, never consuming unrelated pressure', () => {
  const state = loaded()
  const text = '星星正在升起，我很开心'
  const feeling = { emotion: '开心', cause: '新发现', intensity: 80 } as const
  addFeeling(state, feeling, at)
  const sent = [{ person: 'user', id: 'delivery', text, at }]
  settleMotives(state, { input: { ...input, disclosure: '直说', release: { ...feeling, quote: '我很开心' } },
    sent, succeeded: ['read'] }, mind)
  expect(state.needs).toEqual({ social: 0, sharing: 0, curiosity: 0, focus: 0, satisfaction: 1 })
  expect(state.feelings?.[0]?.intensity).toBeCloseTo(48)
  state.needs.social = 0.5
  settleMotives(state, { input, sent, achieved: true }, mind)
  expect(state.needs.social).toBe(0.5)
  expect(state.needs.satisfaction).toBe(0)
})

it('persists the last private plan and accepts only an evidenced goal step for satisfaction', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-needs-'))
  const clock = vi.spyOn(Date, 'now').mockReturnValue(at)
  try {
    const state = reflectionState(root, async () => undefined)
    await state.update('read', {}, (_, rhythm) => {
      rhythm.needs = { ...needs }
      reviseGoal(rhythm, { operation: 'create', intent: '整理资料', priority: 3, reviewSeconds: 60,
        stages: [{ title: '清点', criterion: '清单齐全' }] }, at)
    })
    const round = new BotTurn()
    round.privatePsyche.push(input)
    await observePrivateTurn(state, [{ id: 'u', parentId: null, role: 'user', text: '看什么？' }],
      round, true, async error => { throw error }, '星星正在升起', ['read'])
    const saved = (await state.read()).rhythm!
    expect(saved.needs).toEqual({ social: 0, sharing: 0, curiosity: 0, focus: 0, satisfaction: 1 })
    const action = { id: 'now', immediateGoalId: saved.goals![0]!.id, decision: 'now' as const,
      status: 'completed', assessment: { met: true, evidence: '清单齐全' } }
    await state.observe('wake', undefined, [], [], { ...action, summary: '待核对' })
    expect((await state.read()).rhythm?.needs?.satisfaction).toBe(1)
    await state.observe('wake', undefined, [], [], { ...action, id: 'retry', summary: '已核实清单齐全' })
    const completed = (await state.read()).rhythm!
    expect(completed.needs?.satisfaction).toBe(0)
    expect(completed.affect!.satisfaction).toBeCloseTo(57.5)
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})

it('distinguishes plans, media placeholders, unrelated tools and actual words', () => {
  const state = loaded()
  settleMotives(state, { input: { fulfill: { focus: ONEIRON_TOOLS.wakeup, sharing: '[图片]' } },
    succeeded: [ONEIRON_TOOLS.wakeup], sent: [{ id: 'photo', at, text: '[图片]', written: '' }] }, mind)
  expect(state.needs).toEqual(needs)
  settleMotives(state, { input, expressed: '明天见', succeeded: ['write'] }, mind)
  expect(state.needs).toEqual({ ...needs, social: 0 })
  settleMotives(state, { input, expressed: '看，星星正在升起！' }, mind)
  expect(state.needs).toEqual({ ...needs, social: 0, sharing: 0 })
})
