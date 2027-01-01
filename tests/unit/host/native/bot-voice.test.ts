import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { toolMind } from '../../../../src/shared/bots'
import { reflectionState } from '../../../../src/main/bots/evolution/state'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { learnVoice, personalVoice, spoken, trial, voiceView } from '../../../../src/main/bots/evolution/voice'
import { voiceInstruction } from '../../../../src/main/bots/thinking/voice'

const a = { person: 'a', room: 'g', seq: 1, replyId: 'r1' }
const b = { ...a, person: 'b', seq: 2, replyId: 'r2' }
const review = { previous: 'r1', effect: '喜欢', reason: '好玩' } as const
const month = 30 * 86_400_000

it('keeps the local vocabulary separate from transferable habits and counts a reaction once', () => {
  const state = recover(undefined, 0)
  for (const room of ['g', 'h']) {
    const speaker = { ...a, room }
    const choice = { phrase: '猫饼', context: '打趣', try: '自嘲' } as const
    learnVoice(state, [speaker], choice, 0, '猫饼！')
    spoken(state, room, trial([speaker], choice), '一张猫饼')
    const next = { ...speaker, replyId: 'r3' }
    learnVoice(state, [next], review, 0, '好玩')
    learnVoice(state, [next], review, 0, '好玩')
    const view = voiceView(state, [speaker], 0)!
    expect(view.local).toEqual({ 自嘲: 1 })
    expect(view.phrases[0]).toMatchObject({ text: '猫饼', used: 1, feedback: undefined })
    if (room === 'g') expect(personalVoice(state, 0)).toEqual({})
  }
  expect(personalVoice(state, 0)).toEqual({ 自嘲: 1 })
  expect(personalVoice(state, month * 5)).toEqual({})
  expect(voiceView(state, [b], 0)?.people).toEqual([])
  expect(voiceView(state, [{ ...a, room: 'other' }], 0)).toBeUndefined()
  expect(voiceView(state, [a], month)?.phrases).toEqual([])
})

it('associates negative feedback with the actual phrase only and notices repeated openings', () => {
  const state = recover(undefined, 0)
  learnVoice(state, [a], { phrase: '猜测', context: '玩笑' }, 0, '猫饼')
  expect(voiceView(state, [a], 0)?.phrases).toEqual([])
  learnVoice(state, [a], { phrase: '猫饼', context: '玩笑' }, 0, '猫饼')
  spoken(state, 'g', trial([a], { try: '接梗' }), '今天又是一张猫饼')
  const bad = { ...review, about: '短语', effect: '反感', reason: '别再说了' } as const
  learnVoice(state, [b], bad, 0, '别再说了')
  const next = { ...a, replyId: 'r4' }
  learnVoice(state, [next], bad, 0, '随便')
  expect(voiceView(state, [a], 0)?.last?.previous).toBe('r1')
  learnVoice(state, [next], bad, 0, '别再说了')
  spoken(state, 'g', trial([next]), '今天又是一张纸？')
  const view = voiceView(state, [a], 0)!
  expect(view.last).toMatchObject({ repeated: true, questions: 1 })
  expect(view.phrases[0]?.feedback).toBe(-1)
  expect(view.local).toEqual({})
})

it('learns on actual delivery, survives reopening and respects the growth switch', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-voice-'))
  try {
    const open = (growth = true) => reflectionState(root, async () => undefined, () => ({ ...toolMind, personality: true, growth }))
    const voice = { try: '留白' } as const
    expect(voiceInstruction(voice)).toMatchObject({ expressionTrial: expect.stringContaining('留白') })
    const participation = { cost: 0, voice: trial([a], voice) }
    await open().record('chat', { input: { voice, listening: true }, speakers: [a], pending: participation })
    expect((await open().outlook([[a]])).windows[0]?.voice).toBeUndefined()
    await open().delivered(participation, [a], '嗯。')
    const next = { ...a, replyId: 'later' }
    await open().record('chat', { input: { voice: review, listening: true }, speakers: [next], voiceEvidence: '好玩' })
    expect((await open().outlook([[a]])).windows[0]?.voice?.local).toEqual({ 留白: 1 })
    expect((await open(false).outlook([[a]])).windows[0]?.voice).toBeUndefined()
    const user = { person: 'user', replyId: 'user1' }
    await open().record('chat', { input: { voice }, speakers: [user], privateText: '在吗', expressed: '在。' })
    expect((await open().outlook([[user]])).windows[0]?.voice?.last?.previous).toBe('user1')
  } finally { await rm(root, { recursive: true, force: true }) }
})
