import { afterEach, expect, it, vi } from 'vitest'
import type { Bot } from '../../../../src/shared/bots'
import { botSettings, thoughtRangeDefaults, type ThoughtRange } from '../../../../src/shared/bots'
import { BotReflectionScheduler } from '../../../../src/main/bots/autonomy/reflection-scheduler'

vi.mock('../../../../src/main/bots/autonomy/reflection-cycle', async importOriginal => {
  const actual = await importOriginal<typeof import('../../../../src/main/bots/autonomy/reflection-cycle')>()
  return { ...actual, botReflectionIdleDelay: (pace = 100, _: unknown, range: ThoughtRange) =>
    range.minMinutes === range.maxMinutes ? range.minMinutes * 60_000 : 60_000 * 100 / pace }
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

function timedBot() {
  vi.useFakeTimers()
  const current = bot()
  const timing: { pace: number; range: ThoughtRange; dueAt?: number; lastReviewAt?: number } =
    { pace: 2, range: thoughtRangeDefaults }
  const bots = {
    list: async () => [{ botId: current.botId, name: current.name, status: current.status, mode: current.settings.mode }],
    reflectionEnabled: async () => true, open: vi.fn(async () => current),
    thoughtTiming: vi.fn(async () => ({ ...timing }))
  }
  const reflect = vi.fn(async () => '自发思维完成')
  return { current, timing, bots, reflect, scheduler: new BotReflectionScheduler({ bots, reflect }) }
}

it('retains the random deadline across signals, including an outdated read and withdrawal of an earlier event', async () => {
  const { scheduler, bots, timing, reflect } = timedBot()
  try {
    await scheduler.start()
    await vi.advanceTimersByTimeAsync(20 * 60_000)
    const pending = Promise.withResolvers<typeof timing>()
    bots.thoughtTiming.mockReturnValueOnce(pending.promise)
    const read = scheduler.signal('director')
    scheduler.signal('director')
    pending.resolve({ ...timing, pace: 100, dueAt: Date.now() })
    await read
    expect(bots.thoughtTiming).toHaveBeenCalledTimes(3)
    timing.dueAt = Date.now() + 1_000
    await scheduler.signal('director')
    delete timing.dueAt
    await scheduler.signal('director')
    expect(vi.getTimerCount()).toBe(1)
    await vi.advanceTimersByTimeAsync(30 * 60_000 - 1)
    expect(reflect).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(1)
  } finally { scheduler.stop() }
})

it('resamples only after a range change and allows short fixed random intervals', async () => {
  const { scheduler, timing, reflect } = timedBot()
  try {
    await scheduler.start()
    timing.range = { minMinutes: 3, maxMinutes: 3 }
    await scheduler.refresh()
    await vi.advanceTimersByTimeAsync(120_000)
    timing.range = { ...timing.range }
    await scheduler.signal('director')
    await vi.advanceTimersByTimeAsync(59_999)
    expect(reflect).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(180_001)
    expect(reflect).toHaveBeenCalledTimes(2)
    timing.range = { minMinutes: 120, maxMinutes: 120 }
    timing.dueAt = Date.now()
    await scheduler.refresh()
    await vi.advanceTimersByTimeAsync(599_999)
    expect(reflect).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(3)
  } finally { scheduler.stop() }
})

it('merges due signals during a review and respects persisted and local review times', async () => {
  const { scheduler, timing, reflect } = timedBot()
  const pending = Promise.withResolvers<string>()
  reflect.mockReturnValueOnce(pending.promise)
  timing.lastReviewAt = Date.now() - 9 * 60_000
  timing.dueAt = Date.now()
  try {
    await scheduler.start()
    await vi.advanceTimersByTimeAsync(59_999)
    expect(reflect).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(1)
    timing.dueAt = Date.now()
    scheduler.signal('director')
    await scheduler.refresh()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(vi.getTimerCount()).toBe(0)
    pending.resolve('自发思维完成')
    await vi.advanceTimersByTimeAsync(10 * 60_000 - 1)
    expect(reflect).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(2)
    await scheduler.signal('director')
    await vi.advanceTimersByTimeAsync(11 * 60_000)
    expect(reflect).toHaveBeenCalledTimes(2)
  } finally { scheduler.stop() }
})

it('waits for idle and leaves failed work to the next random opportunity', async () => {
  const { scheduler, timing, reflect } = timedBot()
  reflect.mockResolvedValueOnce('当前会话不空闲，跳过本次自发思维').mockRejectedValueOnce(new Error('busy'))
  try {
    await scheduler.start()
    timing.dueAt = Date.now()
    await scheduler.signal('director')
    await vi.advanceTimersByTimeAsync(1)
    await scheduler.signal('director')
    await vi.advanceTimersByTimeAsync(119_998)
    expect(reflect).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(49 * 60_000)
    expect(reflect).toHaveBeenCalledTimes(3)
  } finally { scheduler.stop() }
})

it.each(['archive', 'stop'])('retires an opening Bot on %s before dispatch', async action => {
  const { scheduler, current, timing, bots, reflect } = timedBot()
  const opening = Promise.withResolvers<Bot>()
  bots.open.mockReturnValueOnce(opening.promise)
  timing.dueAt = Date.now()
  try {
    await scheduler.start()
    await vi.advanceTimersByTimeAsync(1)
    expect(bots.open).toHaveBeenCalledTimes(1)
    if (action === 'archive') {
      current.status = 'archived'
      await scheduler.refresh()
    } else scheduler.stop()
    opening.resolve(current)
    await vi.advanceTimersByTimeAsync(60_000)
    expect(reflect).not.toHaveBeenCalled()
    expect(vi.getTimerCount()).toBe(0)
  } finally { scheduler.stop() }
})

it('starts reflection timers with the service and triggers a bot without opening its conversation', async () => {
  vi.useFakeTimers()
  const current = bot()
  const bots = {
    list: vi.fn(async () => [{ botId: current.botId, name: current.name, status: current.status, mode: current.settings.mode }]),
    reflectionEnabled: async () => true, thoughtTiming: async () => ({ pace: 100, range: thoughtRangeDefaults }),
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
    reflectionEnabled: async () => true, open: async () => current, thoughtTiming: async () => ({ pace, range: thoughtRangeDefaults })
  }
  const reflect = vi.fn(async () => { pace = 50; return '自发思维完成' })
  const scheduler = new BotReflectionScheduler({ bots, reflect })
  try {
    await Promise.all([scheduler.start(), scheduler.refresh()])
    await vi.advanceTimersByTimeAsync(40_000)
    expect(reflect).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(599_999)
    expect(reflect).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(1)
    expect(reflect).toHaveBeenCalledTimes(2)
  } finally { scheduler.stop() }
})

it('checks a cold bot once, then only rearms on enabling reflection', async () => {
  vi.useFakeTimers()
  const disabled = bot({ settings: { ...botSettings('cognition') } })
  const archived = bot({ botId: 'archived', status: 'archived' })
  const rows = [disabled, archived].map(item => ({
    botId: item.botId, name: item.name, status: item.status, mode: item.settings.mode
  }))
  let enabled: boolean | undefined
  const bots = {
    list: vi.fn(async () => rows), open: vi.fn(async () => disabled), thoughtTiming: async () => ({ pace: 100, range: thoughtRangeDefaults }),
    reflectionEnabled: vi.fn(async (_id: string, due = false) => {
      if (due) enabled ??= false
      return enabled
    })
  }
  const reflect = vi.fn(async () => '反思完成')
  const scheduler = new BotReflectionScheduler({ bots, reflect })
  try {
    await scheduler.start()
    await vi.advanceTimersByTimeAsync(180_000)
    expect(bots.reflectionEnabled.mock.calls).toEqual([['director'], ['director', true]])
    expect(vi.getTimerCount()).toBe(0)
    expect(bots.open).not.toHaveBeenCalled()
    enabled = true
    scheduler.changed()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(reflect).toHaveBeenCalledTimes(1)
    enabled = false
    await scheduler.refresh()
    expect(vi.getTimerCount()).toBe(0)
    expect(bots.open).toHaveBeenCalledTimes(1)
  } finally { scheduler.stop() }
})
