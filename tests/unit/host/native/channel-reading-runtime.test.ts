import { expect, test, vi } from 'vitest'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import { runGroupTurn } from '../../../../src/main/bots/groups/runtime'
import { perceptionNotes } from '../../../../src/main/bots/runtime'

async function read(answer: string, usedTools = false) {
  const member = { botId: 'me', name: '星', duty: '' }
  const remember = vi.fn(async () => {})
  const result = await runGroupTurn({ id: 't', phase: 'direct', member, externalChannel: true,
    group: { id: 'g', name: '群', mode: 'free', rounds: 1, announcement: '', host: 'me', members: [member] },
    messages: [{ seq: 1, time: 2, botId: null, name: '甲', text: '稍等', notice: 0 }],
    reading: { updates: [], mentions: [1], waitedSeconds: 0 } },
  { settings: botSettings('direct') } as Bot, new AbortController().signal, {
    history: async () => [], prepare: async () => ({ details: {} }), call: async () => {}, remember,
    respond: async (_, __, ___, project) => project(answer, usedTools)
  })
  return { result, remember }
}

test('only a standalone valid wait before tools can schedule another group action', async () => {
  const waiting = await read('[[WAIT:5]]')
  expect(waiting.result).toMatchObject({ text: '', waitSeconds: 5 })
  expect(waiting.remember).not.toHaveBeenCalled()
  const acted = await read('[[WAIT:5]]', true)
  expect(acted.result.waitSeconds).toBeUndefined()
  expect(acted.result.text).toBe('')
  expect(acted.remember).toHaveBeenCalledWith([expect.objectContaining({ role: 'user' })])
  expect((await read('已完成 [[WAIT:5]]', true)).result.text).toBe('已完成')
})

test.each(['0', '-1', '1.5', '9'.repeat(400)])('finishes and remembers an invalid delay %s without publishing it', async seconds => {
  const { result, remember } = await read(`[[WAIT:${seconds}]]`)
  expect(result.waitSeconds).toBeUndefined()
  expect(result.text).toBe('')
  expect(remember).toHaveBeenCalledOnce()
  expect(perceptionNotes(`{"waitSeconds":${seconds}}`, new Date(), [], false, true).waitSeconds).toBeUndefined()
})

test('distinguishes explicit silence, an empty result and stripped reading controls', async () => {
  expect((await read('[[PASS]]')).result.silence).toBe('pass')
  expect((await read('  ')).result.silence).toBe('empty')
  expect((await read('[[WAIT:0]]')).result.silence).toBe('control')
})

test('preserves the first indented code line in a channel answer', async () => {
  const code = '    [[NEXT]]\n正文'
  expect((await read('\r\n' + code)).result.text).toBe(code)
})

test('a wait-only perception is complete only during group reading', () => {
  const json = '{"waitSeconds":5}'
  const reading = perceptionNotes(json, new Date(), [], false, true)
  expect(reading.waitSeconds).toBe(5)
  expect(reading.formatError).toBeUndefined()
  expect(perceptionNotes(json, new Date(), [], false).formatError).toBeTruthy()
})
