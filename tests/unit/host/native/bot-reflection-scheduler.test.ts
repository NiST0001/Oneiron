import { afterEach, expect, it, vi } from 'vitest'
import type { Bot } from '../../../../src/shared/bots'
import { botSettings } from '../../../../src/shared/bots'
import { BotReflectionScheduler } from '../../../../src/main/bots/reflection-scheduler'

vi.mock('../../../../src/main/bots/cognition-reflection-schedule', async importOriginal => {
  const actual = await importOriginal<typeof import('../../../../src/main/bots/cognition-reflection-schedule')>()
  return { ...actual, botReflectionIdleDelay: (pace = 100) => 60_000 * 100 / pace }
})

const bot = (patch: Partial<Bot> = {}): Bot => ({
  botId: 'director', organizationId: 'org', workspaceBindingId: 'binding', name: '导演',
  description: '', instructions: '', tools: [], model: { provider: 'test', id: 'model' }, rule: '', soul: '',
  embedding: { provider: 'test', identifier: 'embed', modelRevision: '1' }, pluginIds: [],
  settings: { ...botSettings('cognition'), reflection: 'quiet' },
  cwd: '/bots/director/files', sessionId: 'session-1', sessionPath: '/bots/director/sessions/session-1.jsonl',
  status: 'active', ...patch
})

afterEach(() => vi.useRealTimers())

it('starts reflection timers with the service and triggers a bot without opening its conversation', async () => {
  vi.useFakeTimers()
  const current = bot()
  const bots = {
    list: vi.fn(async () => [{ botId: current.botId, name: current.name, status: current.status, mode: current.settings.mode }]),
    open: vi.fn(async () => current)
  }
  const reflect = vi.fn(async () => '反思完成')
  const scheduler = new BotReflectionScheduler({ bots, reflect })
  try {
    await scheduler.start()
    expect(reflect).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(bots.open).toHaveBeenCalledWith('director')
    expect(reflect).toHaveBeenCalledWith(current.cwd, current.sessionPath)
  } finally { scheduler.stop() }
})

it('uses the latest pace on rearm and keeps one timer across concurrent refreshes', async () => {
  vi.useFakeTimers()
  const current = bot()
  let pace = 150
  const bots = {
    list: async () => [{ botId: current.botId, name: current.name, status: current.status, mode: current.settings.mode }],
    open: async () => current, thoughtPace: async () => pace
  }
  const reflect = vi.fn(async () => { pace = 50; return '自发思维完成' })
  const scheduler = new BotReflectionScheduler({ bots, reflect })
  try {
    await Promise.all([scheduler.start(), scheduler.refresh()])
    await vi.advanceTimersByTimeAsync(40_000)
    expect(reflect).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(119_999)
    expect(reflect).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(2)
  } finally { scheduler.stop() }
})

it('keeps the timer without triggering disabled or archived bots', async () => {
  vi.useFakeTimers()
  const disabled = bot({ settings: { ...botSettings('cognition') } })
  const archived = bot({ botId: 'archived', status: 'archived' })
  const rows = [disabled, archived].map(item => ({
    botId: item.botId, name: item.name, status: item.status, mode: item.settings.mode
  }))
  const bots = { list: vi.fn(async () => rows), open: vi.fn(async () => disabled) }
  const reflect = vi.fn(async () => '反思完成')
  const scheduler = new BotReflectionScheduler({ bots, reflect })
  try {
    await scheduler.start()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(bots.open).toHaveBeenCalledWith('director')
    expect(bots.open).not.toHaveBeenCalledWith('archived')
    expect(reflect).not.toHaveBeenCalled()
  } finally { scheduler.stop() }
})
