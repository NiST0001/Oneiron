import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { WakeSchedule, wakeDefaults, wakeTime } from '../../../../src/main/bots/wakeup'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { botSettings } from '../../../../src/shared/bots'

it('defers overnight plans to local quiet end and leaves daytime deadlines alone', () => {
  const hours = { ...wakeDefaults, quietStart: '22:00', quietEnd: '08:00' }
  const time = (day: number, hour: number) => new Date(2026, 5, day, hour).getTime()
  expect(wakeTime(time(1, 22), hours)).toBe(time(2, 8))
  expect(wakeTime(time(2, 7), hours)).toBe(time(2, 8))
  expect(wakeTime(time(2, 12), hours)).toBe(time(2, 12))
})

it('keeps edited intents across restart, waits for idle and consumes the exact plan once', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-wakeup-'))
  vi.useFakeTimers()
  let attempts = 0
  const fire = async (id: string): Promise<string> => {
    if (++attempts === 1) return 'busy'
    const plan = await schedule.claim(id)
    if (plan) consumed.push(plan.intent)
    return 'completed'
  }
  const consumed: string[] = []
  let schedule = new WakeSchedule(home, fire)
  try {
    schedule.activate(true)
    await expect(schedule.update({ operation: 'schedule', seconds: 1, intent: 'disabled' })).rejects.toThrow('关闭')
    await schedule.update(undefined, { ...wakeDefaults, enabled: true })
    const add = (intent: string) => schedule.update({ operation: 'schedule', seconds: 5, intent })
    const { plans: [first, second] } = await add('one').then(() => add('two'))
    await schedule.update({ operation: 'cancel', id: first!.id })
    await schedule.update({ operation: 'update', id: second!.id, seconds: 2, intent: 'resume' })
    await schedule.shutdown()
    await vi.advanceTimersByTimeAsync(5000)
    schedule = new WakeSchedule(home, fire)
    schedule.activate(true)
    await schedule.read()
    await vi.advanceTimersByTimeAsync(1)
    expect((await schedule.read()).plans).toHaveLength(1)
    await vi.advanceTimersByTimeAsync(2000)
    expect((await schedule.read()).plans).toEqual([])
    expect(await schedule.claim(second!.id)).toBeNull()
    expect(consumed).toEqual(['resume'])
  } finally {
    await schedule.shutdown()
    vi.useRealTimers()
    await rm(home, { recursive: true, force: true })
  }
})

it.each([false, true])('publishes only with wake speech enabled (%s), without reflection or memory', async speak => {
  const model = { provider: 'fixture', id: 'offline' }
  const bot = { settings: botSettings('cognition'), wakeup: { ...wakeDefaults, enabled: true, speak },
    model, tools: [], cwd: tmpdir(), embedding: null }
  const messages: unknown[] = [], commands: string[] = [], entries: string[] = []
  let idle = false
  const ctx = { isIdle: () => idle, sessionManager: { getBranch: () => [] } }
  const session = { model, agent: { state: { messages: [] } }, getActiveToolNames: () => [],
    sessionManager: { appendMessage: (m: unknown) => messages.push(m) }, extensionRunner: { createCommandContext: () => ctx } }
  const runtime = await createBotRuntime(async op => {
    commands.push(op.action)
    if (op.action === 'profile') return bot
    if (op.action === 'wake.claim') return { intent: 'check', speak }
  }, join(tmpdir(), 'sessions', 'bot.jsonl'), () => session as any, () => ({} as any),
  async task => ({ name: task.name, status: 'completed', answeredBy: { api: 'openai-completions', provider: 'fixture', model: 'offline' },
    text: JSON.stringify({ message: 'ready' }) }), tmpdir(), [], () => true)
  await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {}, appendEntry: (name: string) => entries.push(name) } as any)
  expect(await runtime.wake('plan')).toBe('busy')
  expect(commands).not.toContain('wake.claim')
  idle = true
  expect(await runtime.wake('plan')).toBe('completed')
  expect(commands).not.toContain('reflect')
  expect(entries).toEqual(speak ? ['oneiron-bot-wakeup'] : [])
  expect(messages).toHaveLength(speak ? 1 : 0)
})
