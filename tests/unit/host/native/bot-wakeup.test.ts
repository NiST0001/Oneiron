import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { WakeSchedule, wakeDefaults, wakeTime } from '../../../../src/main/bots/autonomy/wakeup'
import { thoughtStatus } from '../../../../src/main/bots/evolution/reflection'
import { appendHistory, historyPage, wakeProgress } from '../../../../src/main/bots/operation-history'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { WakeTurn, wakeContext } from '../../../../src/main/bots/autonomy/wake'
import { botSettings } from '../../../../src/shared/bots'

it('defers overnight plans to local quiet end and leaves daytime deadlines alone', () => {
  const hours = { ...wakeDefaults, quietStart: '22:00', quietEnd: '08:00' }
  const time = (day: number, hour: number) => new Date(2026, 5, day, hour).getTime()
  expect(wakeTime(time(1, 22), hours)).toBe(time(2, 8))
  expect(wakeTime(time(2, 7), hours)).toBe(time(2, 8))
  expect(wakeTime(time(2, 12), hours)).toBe(time(2, 12))
})

it('reads only the linked step when unrelated goals run between two wakes', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-steps-'))
  try {
    appendHistory(home, 'wakeup', 1, { planId: 'a', summary: '星图' })
    appendHistory(home, 'wakeup', 2, { planId: 'b', summary: '旅行' })
    expect(historyPage(home, 'wakeup', 0, 1, 'a').items[0]?.summary).toBe('星图')
    appendHistory(home, 'wakeup', 3, { planId: 'retry', previousId: 'a', status: 'failed' })
    expect(wakeProgress(home, 'retry')).toMatchObject({ previous: { planId: 'retry', status: 'failed' }, summary: '星图' })
  } finally { await rm(home, { recursive: true, force: true }) }
})

it('uses the saved successor for both goal feedback and execution history after edits', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-goal-'))
  try {
    const turn = new WakeTurn('a')
    const next = { id: 'b', previousId: 'a', at: 12, intent: '下一步' }
    const other = { ...next, id: 'c', previousId: 'other' }
    turn.link({ plans: [next, other], changedId: next.id })
    const sibling = { ...next, id: 'd' }
    turn.link({ plans: [other, sibling, next], changedId: other.id })
    const result = turn.finish(home, { scheduled: 1, started: 2, intent: '核对', summary: '已核对' }, 'completed', 'test')
    expect(result).toMatchObject({ id: 'a', nextStep: 'b', summary: '已核对' })
    expect(wakeContext(home, next)).toMatchObject({ intent: '下一步\n本目标最近进展：已核对',
      progress: { previous: { planId: 'a', nextStep: 'b', at: result.at, started: 2, scheduled: 1 } } })
  } finally { await rm(home, { recursive: true, force: true }) }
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

it('keeps legacy timed plans paused until autonomous activity is enabled', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-legacy-'))
  const schedule = new WakeSchedule(home, async () => 'busy')
  try {
    const plans = [{ id: 'saved', intent: 'resume', at: Date.now() + 10_000 }]
    await writeFile(join(home, 'wakeup.json'), JSON.stringify({ ...wakeDefaults, enabled: true, speak: false, plans }))
    expect(await schedule.read()).toMatchObject({ enabled: false, plans })
    const resumed = await schedule.update(undefined, { ...wakeDefaults, enabled: true })
    expect(resumed.next).toEqual(plans[0])
    expect(resumed).not.toHaveProperty('speak')
  } finally {
    await schedule.shutdown()
    await rm(home, { recursive: true, force: true })
  }
})

it('wakes once on enable, then waits for explicit plans', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-idle-'))
  vi.useFakeTimers()
  const schedule = new WakeSchedule(home, async id => {
    await schedule.claim(id)
    return 'completed'
  })
  try {
    schedule.activate(true)
    const on = { ...wakeDefaults, enabled: true }
    const first = await schedule.update(undefined, on)
    expect(first.next?.at).toBe(Date.now() + 60_000)
    await vi.advanceTimersByTimeAsync(60_000)
    expect((await schedule.read()).next).toBeUndefined()
    await vi.advanceTimersByTimeAsync(7_200_000)
    expect((await schedule.read()).next).toBeUndefined()
    const plan = await schedule.update({ operation: 'schedule', seconds: 7200, intent: 'later' })
    expect(plan.next?.intent).toBe('later')
    expect((await schedule.update(undefined, wakeDefaults)).next).toBeUndefined()
    await vi.advanceTimersByTimeAsync(7200_000)
    expect((await schedule.update(undefined, on)).next?.intent).toBe('later')
  } finally {
    await schedule.shutdown()
    vi.useRealTimers()
    await rm(home, { recursive: true, force: true })
  }
})

it('drops old idle deadlines, retries only before claim and keeps interrupted plans for manual recovery', async () => {
  const home = await mkdtemp(join(tmpdir(), 'bot-resume-'))
  const on = { ...wakeDefaults, enabled: true }
  vi.useFakeTimers()
  let calls = 0
  const fire = async (id: string, signal: AbortSignal): Promise<string> => {
    if (++calls === 1) return 'failed'
    await schedule.claim(id)
    await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve(), { once: true }))
    return 'aborted'
  }
  let schedule = new WakeSchedule(home, fire)
  try {
    await writeFile(join(home, 'wakeup.json'), JSON.stringify({ ...on, plans: [], idleAt: Date.now() }))
    schedule.activate(true)
    expect((await schedule.read()).next).toBeUndefined()
    const { next } = await schedule.update({ operation: 'schedule', seconds: 1, intent: 'check' })
    await vi.advanceTimersByTimeAsync(1000)
    expect((await schedule.read()).next?.at).toBe(Date.now() + 60_000)
    await vi.advanceTimersByTimeAsync(60_000)
    expect((await schedule.read()).next).toBeUndefined()
    expect(calls).toBe(2)
    await schedule.update(undefined, wakeDefaults)
    await schedule.shutdown()
    schedule = new WakeSchedule(home, fire)
    schedule.activate(true)
    const paused = await schedule.update(undefined, on)
    expect(paused.plans).toMatchObject([{ id: next!.id, intent: 'check', interrupted: true }])
    expect(paused.next).toBeUndefined()
    await vi.advanceTimersByTimeAsync(7_200_000)
    expect(calls).toBe(2)
    const resumed = await schedule.update({ operation: 'update', id: next!.id, seconds: 90 }, on)
    expect(resumed.next?.at).toBe(Date.now() + 90_000)
    expect(resumed.next?.id).not.toBe(next!.id)
    expect(resumed.next?.previousId).toBe(next!.id)
    await schedule.update({ operation: 'update', id: resumed.next!.id, intent: 'check again' })
    expect((await schedule.read()).plans).toEqual([{ ...resumed.next, intent: 'check again' }])
  } finally {
    await schedule.shutdown()
    vi.useRealTimers()
    await rm(home, { recursive: true, force: true })
  }
})

it.each(['private', 'now', 'later'])('dispatches spontaneous activity %s and respects a tool change during the decision', async mode => {
  const home = await mkdtemp(join(tmpdir(), 'bot-thought-wake-'))
  const dir = join(home, 'runtime')
  const schedule = new WakeSchedule(dir, async () => 'busy')
  try {
    await mkdir(dir)
    schedule.activate(true)
    await schedule.update(undefined, { ...wakeDefaults, enabled: true })
    const model = { provider: 'fixture', id: 'offline' }
    const settings = botSettings('cognition')
    settings.reflection = 'proactive'
    settings.thoughts = { randomness: 0, depth: 0, moodSwing: 0, initiative: 100 }
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
    const messages: unknown[] = []
    const session = { model, agent: { state: { messages: [] } }, getActiveToolNames: () => [],
      sessionManager: { appendMessage: (message: unknown) => { messages.push(message); return 'sent' } },
      extensionRunner: { createCommandContext: () => ctx } }
    let revision = 0
    const executed: unknown[] = [], decisions: string[] = [], edits: string[] = []
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return { settings, wakeup: await schedule.read(), model, tools: [], projects: [], cwd: home, embedding: {} }
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return { social: [], strategy: [], character: [], revision: 0 }
      if (op.action === 'reflect') return [{ id: 'm', revision: ++revision, content: '旅行' }]
      if (op.action === 'wake.claim' || op.action === 'wakeup') edits.push(op.action)
      if (op.action === 'wakeup') return schedule.update(op.edit)
    }, join(home, 'sessions', 'bot.jsonl'), () => session as any, () => ({ getModel: () => model } as any),
    async task => {
      if (task.name === 'decision' && revision === 3) settings.disabledCapabilities = ['tool:oneiron_wakeup']
      if (task.botWakeup) {
        executed.push(JSON.parse(task.task))
        return { name: task.name, status: 'completed', text: '{"summary":"已核对"}' }
      }
      if (task.name === 'decision' || task.name === 'understanding') decisions.push(task.name)
      if (mode === 'private') return { name: task.name, status: 'completed',
        answeredBy: { api: 'openai-completions', provider: 'fixture', model: 'offline' },
        text: '{"activity":{"mode":"now","target":"private"},"message":"旅途愉快"}' }
      const activity = { intent: revision === 3 ? '改期' : '核对行程', ...(mode === 'now' ? { mode } : { seconds: 600 }) }
      return { name: task.name, status: 'completed', text: JSON.stringify({ speak: false, activity }) }
    }, home, [], () => true)
    await runtime.extension({ on() {}, appendEntry() {}, getActiveTools: () => mode === 'private' ? [] : ['oneiron_wakeup'], setActiveTools() {} } as any)
    const attempts = mode === 'later' ? 3 : 1
    for (let i = 0; i < attempts; i++) expect(await runtime.reflect()).toBe('自发思维完成')
    expect(revision).toBe(attempts)
    expect(decisions).toEqual(Array(attempts).fill(['understanding', 'decision']).flat())
    if (mode === 'now') {
      const { items } = historyPage(dir, 'wakeup', 0, 10)
      expect(items).toMatchObject([{ status: 'completed', summary: '已核对', intent: '核对行程' }])
      expect(items[0]).not.toHaveProperty('scheduled')
    }
    expect(edits).toEqual(mode === 'later' ? ['wakeup'] : [])
    expect(messages).toHaveLength(mode === 'private' ? 1 : 0)
    if (mode === 'private') {
      expect(historyPage(dir, 'wakeup', 0, 10).items).toMatchObject([{ decision: 'now', message: '旅途愉快' }])
      expect((await thoughtStatus(dir)).thoughts).toMatchObject([{ spoken: true }])
    }
    expect(executed).toMatchObject(mode === 'now' ? [{ decision: '核对行程' }] : [])
    expect((await schedule.read()).plans).toMatchObject(mode === 'later' ? [{ intent: '核对行程' }] : [])
  } finally {
    await schedule.shutdown()
    await rm(home, { recursive: true, force: true })
  }
})

it.each(['direct', 'cognition'] as const)('uses one grant for planning and messages in %s mode', async mode => {
  const home = await mkdtemp(join(tmpdir(), 'bot-awake-'))
  try {
    await mkdir(join(home, 'runtime'))
    const model = { provider: 'fixture', id: 'offline' }
    const bot = { settings: botSettings(mode), wakeup: { ...wakeDefaults }, name: 'test',
      model, tools: [], projects: [], cwd: home, embedding: null }
    const messages: unknown[] = [], commands: string[] = [], entries: string[] = [], stages: string[] = []
    let idle = false, result = JSON.stringify({ summary: 'checked', message: 'ready' })
    const ctx = { isIdle: () => idle, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' },
      ui: { notify(message: string) { throw new Error(message) } } }
    const session = { model, agent: { state: { messages: [] } }, getActiveToolNames: () => [],
      sessionManager: { appendMessage: (m: unknown) => messages.push(m) }, extensionRunner: { createCommandContext: () => ctx } }
    let outreachSignal: AbortSignal | undefined
    const runtime = await createBotRuntime(async (op, signal) => {
      commands.push(op.action)
      if (op.action === 'outreach') outreachSignal = signal
      if (op.action === 'profile') return bot
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return { social: [], strategy: [], character: [], revision: 0 }
      if (op.action === 'channelRead') return []
      if (op.action === 'wake.claim') return { intent: 'check', at: Date.now() }
      if (op.action === 'wakeup') {
        expect(op.edit).toEqual({ operation: 'schedule', seconds: 300, intent: '再次核对', continueGoal: true })
        return { plans: [{ id: 'next', previousId: 'later' }], changedId: 'next' }
      }
    }, join(home, 'sessions', 'bot.jsonl'), () => session as any, () => ({ getModel: () => model } as any),
    async (task, signal) => {
      stages.push(task.name)
      if (task.botStage) {
        if (task.name === 'understanding') expect(JSON.parse(task.task).wakeIntent).toContain('check')
        else {
          expect(task.task).not.toMatch(/wakeIntent|recentDialogue/)
          if (result === 'later') return { name: task.name, status: 'completed',
            text: '{"activity":{"mode":"later","seconds":300,"intent":"再次核对"}}' }
          if (result !== 'rest') expect(JSON.parse(task.task)).toMatchObject({
            fatigue: 100, interests: [{ topic: '星云', strength: 45 }]
          })
        }
        return { name: task.name, status: 'completed', text: task.name === 'decision' ? result === 'rest' ? '{"endTurn":true}' : '{"steps":[]}' : '{"dialogue":[]}' }
      }
      expect(task.botWakeup).toBe(true)
      if (mode === 'cognition') {
        expect(JSON.parse(task.task)).toHaveProperty('decision')
        expect(task.task).not.toMatch(/wakeIntent|recentDialogue|previous|check/)
      }
      if (result === 'cancel') {
        await runtime.wake('other', true)
        expect(signal.aborted).toBe(false)
        await runtime.wake('cancel', true)
        expect(signal.aborted).toBe(true)
        return { name: task.name, status: 'aborted', text: '' }
      }
      const reader = runtime.tools.find(t => t.name === 'oneiron_channel_read')!
      await reader.execute('lookup', { operation: 'list' } as never, signal, undefined, {} as any)
      expect(commands.at(-1)).toBe('channelRead')
      const group = runtime.tools.find(t => t.name === 'oneiron_group')!
      const send = () => group.execute('call', { operation: 'send', groupId: 'a', text: 'ready' } as never,
        undefined, undefined, {} as any)
      await send()
      bot.wakeup.enabled = false
      await expect(send()).rejects.toThrow('自主活动已关闭')
      const connection = runtime.tools.find(t => t.name === 'oneiron_channel_connection')!
      const connect = () => connection.execute('connect', { operation: 'connect', provider: 'onebot11', appId: '123' } as never, signal, undefined, {} as any)
      await expect(connect()).rejects.toThrow('自主活动已关闭')
      const manage = runtime.tools.find(t => t.name === 'oneiron_channel_manage')!
      const list = () => manage.execute('list', { operation: 'get_group_list', appId: '123' } as never, signal, undefined, {} as any)
      await expect(list()).rejects.toThrow('自主活动已关闭')
      const qq = runtime.tools.find(t => t.name === 'oneiron_outreach')!
      await expect(qq.execute('send', { operation: 'send', appId: '123', kind: 'user', id: '42', text: 'ready' } as never,
        undefined, undefined, {} as any)).rejects.toThrow('自主活动已关闭')
      const official = { operation: 'send', provider: 'qq', appId: '123', kind: 'group', id: 'GROUP_OPENID', text: 'hi' }
      await expect(qq.execute('send', official as never, signal, undefined, {} as any)).rejects.toThrow('自主活动已关闭')
      bot.wakeup.enabled = true
      await connect()
      expect(commands.at(-1)).toBe('channelConnection')
      await list()
      expect(commands.at(-1)).toBe('channelManage')
      await qq.execute('send', official as never, signal, undefined, {} as any)
      expect(commands.at(-1)).toBe('outreach')
      expect(outreachSignal).toBe(signal)
      return { name: task.name, status: 'completed', answeredBy: { api: 'openai-completions', provider: 'fixture', model: 'offline' },
        text: result }
    }, home, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => ['oneiron_wakeup'], setActiveTools() {},
      appendEntry: (name: string) => entries.push(name) } as any)
    expect(await runtime.wake('plan')).toBe('busy')
    idle = true
    expect(await runtime.wake('plan')).toBe('disabled')
    expect(commands).not.toContain('wake.claim')
    bot.wakeup.enabled = true
    if (mode === 'cognition') await writeFile(join(home, 'runtime', 'reflection.json'), JSON.stringify({
      recent: [], rhythm: { at: Date.now(), fatigue: 100, interests: [{ topic: '星云', strength: 45, sources: ['a', 'b'] }] }
    }))
    expect(await runtime.wake('plan')).toBe('completed')
    expect(stages).toEqual(mode === 'direct' ? ['wakeup'] : ['understanding', 'decision', 'wakeup'])
    expect(commands.filter(op => op === 'group')).toHaveLength(1)
    expect(commands).not.toContain('reflect')
    expect(entries).toEqual(['oneiron-bot-wakeup'])
    expect(messages).toHaveLength(1)
    expect(historyPage(join(home, 'runtime'), 'wakeup', 0, 10).items).toMatchObject([
      { status: 'completed', summary: 'checked', message: 'ready', intent: 'check' }])
    if (mode === 'cognition') {
      expect((await thoughtStatus(join(home, 'runtime'))).fatigue).toBe(100)
      result = 'rest'
      stages.length = 0
      expect(await runtime.wake('rest')).toBe('completed')
      expect((await thoughtStatus(join(home, 'runtime'))).fatigue).toBe(88)
      expect(stages).toEqual(['understanding', 'decision'])
      result = 'later'
      stages.length = 0
      expect(await runtime.wake('later')).toBe('completed')
      expect(stages).toEqual(['understanding', 'decision'])
      expect(commands.filter(op => op === 'wakeup')).toHaveLength(1)
      expect(historyPage(join(home, 'runtime'), 'wakeup', 0, 2).items).toMatchObject([
        { decision: 'later', nextStep: 'next' }, { decision: 'silent' }
      ])
      expect(messages).toHaveLength(1)
    }
    if (mode === 'direct') {
      result = 'cancel'
      expect(await runtime.wake('cancel')).toBe('aborted')
      result = '{"message":"missing summary"}'
      expect(await runtime.wake('invalid')).toBe('failed')
      expect(messages).toHaveLength(1)
      expect(historyPage(join(home, 'runtime'), 'wakeup', 0, 1).items[0]).toMatchObject({ status: 'failed' })
      await writeFile(join(home, 'runtime', 'wakeup-history.sqlite'), 'invalid database')
      result = '{"summary":"still running"}'
      expect(await runtime.wake('damaged-history')).toBe('completed')
    }
  } finally { await rm(home, { recursive: true, force: true }) }
})
