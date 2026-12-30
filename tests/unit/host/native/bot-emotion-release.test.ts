import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { toolMind } from '../../../../src/shared/bots'
import { reflectionState, reflectionTiming } from '../../../../src/main/bots/evolution/state'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { observePrivateTurn } from '../../../../src/main/bots/feedback/private'
import { BotTurn } from '../../../../src/main/bots/runtime/turn'

const mind = { ...toolMind, mood: true, people: true }
const feeling = { emotion: '紧张', cause: '约定', intensity: 80 } as const
const quote = '其实我有些紧张'
const expression = { disclosure: '直说', release: { emotion: feeling.emotion, cause: feeling.cause, quote } }
const port = async (op: { action: string }) => op.action === 'reflect' ? [] : { revision: 0, social: [], strategy: [], character: [] }
async function setup() {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-emotion-'))
  const at = Date.now(), clock = vi.spyOn(Date, 'now').mockReturnValue(at)
  const state = reflectionState(root, port, () => mind)
  const strength = async () => (await state.read()).rhythm?.feelings?.find(f => f.emotion === feeling.emotion)?.intensity
  return { root, at, state, strength, clock, close() { clock.mockRestore(); return rm(root, { recursive: true, force: true }) } }
}

it('reopens mood pressure without memories and consumes only the opportunity on silent reflection', async () => {
  const { root, at, state, strength, clock, close } = await setup()
  try {
    await state.observe('chat', { feelings: [feeling] })
    const due = at + 20 * 60_000
    expect((await reflectionTiming(root)).dueAt).toBe(due)
    expect((await reflectionTiming(root, true, false)).dueAt).toBeUndefined()
    clock.mockReturnValue(due)
    const saved = botState(root, port, () => 0, () => mind)
    const send = vi.fn()
    await saved.review(async role => role === 'decision' ?
      JSON.stringify({ activity: { mode: 'silent' }, psyche: expression }) : '{}', true, send, () => true, mind)
    expect(send).not.toHaveBeenCalled()
    expect((await saved.status()).thoughts?.[0]?.source).toContain('情绪积压')
    expect(await strength()).toBeCloseTo(80 * 0.5 ** (1 / 6))
    expect((await reflectionTiming(root)).dueAt).toBeUndefined()
  } finally { await close() }
})

it.each([['含蓄', quote, 64], ['直说', quote, 48], ['保留', quote, 80], ['直说', '知道了', 80],
  ['直说', undefined, 80]] as const)('settles one private expression: %s / %s', async (disclosure, text, expected) => {
  const { state, strength, close } = await setup()
  try {
    const round = new BotTurn()
    round.privatePsyche.push({ ...expression, disclosure, feelings: [feeling] })
    await observePrivateTurn(state, [{ id: 'u', role: 'user', parentId: null, text: '明天见' }],
      round, false, async error => { throw error }, text)
    expect(await strength()).toBeCloseTo(expected)
  } finally { await close() }
})

it('uses real words once and matches the first welcome to the actual conversation', async () => {
  const { at, state, strength, clock, close } = await setup()
  try {
    const post = { id: 'post', room: 'r', person: 'a', text: quote, at }
    await state.observe('chat', { feelings: [feeling] })
    await state.observe('wake', expression, [], [{ ...post, id: 'media', written: '' }])
    expect(await strength()).toBe(80)
    clock.mockReturnValue(at + 1)
    await state.observe('wake', expression, [], [{ ...post, at: at + 1 }, { ...post, id: 'copy', person: 'b' }])
    expect(await strength()).toBeCloseTo(48)
    clock.mockReturnValue(at + 5)
    const reply = (room: string, replyId: string) => state.observe('chat', { feedback: { id: 'post', signal: '欢迎' } },
      [{ person: 'a', room, replyId, at: at + 5 }])
    await reply('other', 'first')
    expect(await strength()).toBeCloseTo(48)
    await reply('r', 'second')
    expect(await strength()).toBeCloseTo(32)
    await reply('r', 'second')
    expect(await strength()).toBeCloseTo(32)
  } finally { await close() }
})
