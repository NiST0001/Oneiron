import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { reflectionState } from '../../../../src/main/bots/evolution/state'
import { observePrivateTurn } from '../../../../src/main/bots/feedback/private'
import { expect, it, vi } from 'vitest'
import { experience, recover } from '../../../../src/main/bots/evolution/rhythm'
import { applyWork, type Load } from '../../../../src/main/bots/evolution/workload'
import { BotTurn } from '../../../../src/main/bots/runtime/turn'

const hour = 3_600_000
function run(load: Load, hours: number, count: number) {
  let state = recover(undefined, 0)
  for (let i = 1; i <= count; i++) {
    const start = state.at, end = hour * hours * i / count
    state = experience(state, 'chat', undefined, undefined, end)
    applyWork(state, { start, end }, { load }, 'chat', true)
  }
  return state
}

it.each([
  ['闲聊', 1 / 6, 20, 0.14, 0.2],
  ['普通工作', 0.5, 50, 1, 3],
  ['深入思考', 2, 120, 10, 20],
  ['复杂工作', 4, 240, 30, 50]
] as const)('charges %s by active time regardless of message count', (load, hours, count, min, max) => {
  const many = run(load, hours, count), one = run(load, hours, 1)
  expect(many.affect.fatigue).toBeCloseTo(one.affect.fatigue, 8)
  expect(many.affect.energy).toBeCloseTo(one.affect.energy, 8)
  expect(many.affect.fatigue).toBeGreaterThan(min)
  expect(many.affect.fatigue).toBeLessThan(max)
})

it('charges a steered tool turn once, keeps continuity after reopening, and resets on rest', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-load-'))
  const clock = vi.spyOn(Date, 'now').mockReturnValue(hour)
  try {
    const open = () => reflectionState(root, async () => undefined)
    const turn = new BotTurn()
    turn.workStarted = 0
    turn.privatePsyche.push({ load: '闲聊' }, { load: '深入思考' })
    await observePrivateTurn(open(), ['a', 'b'].map(id => ({ id, role: 'user', parentId: null, text: id })),
      turn, true, async error => { throw error }, '好了', ['read'], turn.takeWork(true))
    const saved = (await open().read()).rhythm!
    expect(saved.work).toEqual({ hours: 1, end: hour })
    expect(saved.affect!.fatigue).toBeCloseTo(run('深入思考', 1, 1).affect.fatigue)
    clock.mockReturnValue(2 * hour)
    await open().recordWork({ start: hour, end: 2 * hour }, '深入思考')
    expect((await open().read()).rhythm?.affect?.fatigue).toBeCloseTo(run('深入思考', 2, 1).affect.fatigue)
    await open().observe('rest')
    expect((await open().read()).rhythm?.work).toBeUndefined()
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})

it('deduplicates overlaps, excludes breaks and relaxes the sustained-work multiplier', () => {
  const state = run('普通工作', 2, 1)
  const snapshot = structuredClone(state)
  applyWork(state, { start: hour, end: 2 * hour }, undefined, 'tool', true)
  expect(state).toEqual(snapshot)
  const next = recover(state, 4 * hour)
  applyWork(next, { start: 3 * hour, end: 4 * hour, tools: true }, undefined, 'chat', true)
  expect(next.work?.hours).toBeCloseTo(1.125)
  expect(next.affect.fatigue).toBeLessThan(run('普通工作', 3, 1).affect.fatigue)
  const turn = new BotTurn()
  turn.workStarted = hour
  expect(turn.takeWork(true, 2 * hour)).toEqual({ start: hour, end: 2 * hour, tools: true })
  expect(turn.takeWork()).toBeUndefined()
})

it('excludes overlapping approvals and questions and credits only actual active intervals', () => {
  const clock = vi.spyOn(Date, 'now').mockReturnValue(hour)
  try {
    const turn = new BotTurn()
    turn.workStarted = 0
    const resume = turn.pauseWork()!
    clock.mockReturnValue(1.5 * hour)
    const answer = turn.pauseWork()!
    clock.mockReturnValue(2 * hour)
    resume()
    clock.mockReturnValue(3 * hour)
    answer()
    const state = recover(undefined, 4 * hour)
    applyWork(state, turn.takeWork(true, state.at)!, undefined, 'chat', true)
    const expected = recover(run('普通工作', 1, 1), state.at)
    applyWork(expected, { start: 3 * hour, end: 4 * hour, tools: true }, undefined, 'chat', true)
    expect(state.affect.fatigue).toBeCloseTo(expected.affect.fatigue, 9)
    expect(state.work).toEqual(expected.work)
  } finally { clock.mockRestore() }
})

it('lets enthusiasm restore energy while fatigue remains, and keeps emotional load opt-in', () => {
  const engaged = run('兴趣交流', 1, 1)
  expect(engaged.affect.energy).toBeGreaterThan(recover(recover(undefined, 0), hour).affect.energy)
  expect(engaged.affect.fatigue).toBeGreaterThan(0)
  const state = recover(undefined, hour)
  state.feelings = [{ emotion: '紧张', cause: '挫折', intensity: 90, at: hour }]
  const quiet = structuredClone(state)
  for (const item of [state, quiet]) applyWork(item, { start: 0, end: hour }, {}, 'chat', item === state)
  expect(state.affect.fatigue).toBeGreaterThan(quiet.affect.fatigue)
  expect(state.affect.energy).toBeLessThan(quiet.affect.energy)
})
