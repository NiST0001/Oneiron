import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { reflectionState } from '../../../../src/main/bots/evolution/state'
import { observePrivateTurn } from '../../../../src/main/bots/feedback/private'
import { expect, it, vi } from 'vitest'
import { applyDelivery, experience, recover } from '../../../../src/main/bots/evolution/rhythm'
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

it('charges social time once across group and private paths, excluding waits and listening', () => {
  const cost = (event: string, conversation: boolean, listening = false) => {
    const state = recover(undefined, hour)
    const pending = conversation ? { cost: 0 } : undefined
    applyWork(state, { start: 0, end: hour, pending, waits: [{ start: 0, end: hour / 2 }] },
      { listening, load: '闲聊' }, event, true)
    if (pending) expect(state.affect.tolerance).toBe(75)
    return pending?.cost ?? 75 - state.affect.tolerance
  }
  expect(cost('chat', false)).toBeCloseTo(1.228, 2)
  expect(cost('read', true)).toBeCloseTo(cost('chat', false))
  expect(cost('tool', true)).toBeCloseTo(cost('chat', false))
  expect(cost('chat', false, true)).toBe(0)
  expect(cost('tool', false)).toBe(0)
  expect(run('兴趣交流', 1, 1).affect.tolerance).toBeGreaterThan(run('闲聊', 1, 1).affect.tolerance)
  expect(run('情绪冲突', 1, 1).affect.tolerance).toBeLessThan(run('闲聊', 1, 1).affect.tolerance)
})

it('keeps the active side of a steered conversation and clips a wait crossing the cut', async () => {
  const round = new BotTurn()
  round.privatePsyche.push({ load: '闲聊' }, { listening: true })
  round.privateCuts.push(hour / 2)
  const state = recover(undefined, hour)
  const work = { start: 0, end: hour, waits: [{ start: hour / 4, end: 3 * hour / 4 }] }
  await observePrivateTurn({ async record(event, { input, work: slice }) {
    applyWork(state, slice!, input, event, true)
  }, async recordTools() {} }, ['a','b'].map(id => ({ id, role: 'user', parentId: null, text: id })),
  round, false, async error => { throw error }, undefined, [], work)
  const expected = recover(undefined, hour)
  applyWork(expected, { start: 0, end: hour / 4 }, { load: '闲聊' }, 'chat', true)
  expect(state.affect.tolerance).toBeCloseTo(expected.affect.tolerance, 9)
  expect(state.work?.end).toBe(hour)
})

it('settles delivered time and tone against the same decayed relationship, once per speaker', () => {
  const month = 30 * 24 * hour
  const previous = { ...recover(undefined, month), rapport: { at: 0, value: 0, bonds: { a: 1, b: -1 } } }
  const speaker = { person: 'a', replyId: 'r1' }
  const next = applyDelivery(previous, { cost: 2, experience: 1 }, [speaker, speaker], month)
  expect(next.affect.tolerance).toBeCloseTo(75 - 2.1 * 0.75 + 1.3)
  expect(next.rapport?.bonds).toEqual({ a: 0.52, b: -0.5 })
  expect(next.rapport?.value).toBeCloseTo(0.02 / 3)
  expect(next.conversationDensity).toBe(1)
  expect(previous.rapport.bonds).toEqual({ a: 1, b: -1 })
})

it('uses the same scoped interest and relationship for private and deferred work', () => {
  const effort = { load: '闲聊' as const, sameInterest: '天文' }
  const cost = (group: boolean, relationship: number, interest = true) => {
    const state = recover(undefined, hour)
    state.topics = [{ topic: '天文', interest: { strength: 80, sources: ['a','b'] }, motives: [] }]
    const pending = group ? { cost: 0 } : undefined
    applyWork(state, { start: 0, end: hour, pending }, interest ? effort : { load: '闲聊' },
      group ? 'read' : 'chat', true, group ? 1 : relationship)
    return pending ? pending.cost * relationship : 75 - state.affect.tolerance
  }
  expect(cost(true, 0.5)).toBeCloseTo(cost(false, 0.5), 9)
  expect(cost(true, 0.5)).toBeCloseTo(cost(true, 1, false) * 0.3, 9)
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
