import { mkdir, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { emptyUsage, type SubagentTask } from '../../../../src/main/agent/subagents'
import { memoryBatch } from '../../../../src/main/bots/feedback/memory-batch'
import { extractionPage, trackExtraction } from '../../../../src/main/bots/feedback/memory-history'
import { conversation, groupEvidence, privateExperience, wakeExperience } from '../../../../src/main/bots/perception/experience'
import { evidenceReader } from '../../../../src/main/bots/feedback/memory-evidence'
import { mediaExtension } from '../../../../src/main/multimodal/runtime'
import { dialogueTime, localTime } from '../../../../src/main/bots/perception/time'
import { BotTurn } from '../../../../src/main/bots/runtime/turn'
import { missingReply, privateOutcome, toolReceipts } from '../../../../src/main/bots/feedback/outcome'
import { publishInitiative } from '../../../../src/main/bots/autonomy/initiative'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { observe } from '../../../../src/main/bots/cognition/social-store'
import { cognitionContext } from '../../../../src/main/bots/cognition/store'
import { dbTest } from './cognition-db'
import type { Client } from 'pg'
import { botSettings, toolMind, type BotOperation, type BotTurnEntry } from '../../../../src/shared/bots'
import { ONEIRON_TOOLS } from '../../../../src/shared/capabilities'
import { expect, it } from 'vitest'
import { SettingsManager, type ContextEvent, type SessionEntry } from '@earendil-works/pi-coding-agent'
import { botContext, botSessionSettings } from '../../../../src/main/bots/perception/context'

const user = (content: string) => ({ role: 'user' as const, content, timestamp: 1 })

it('counts visible text before tools only for the latest private input and a normal finish', () => {
  const base = { type: 'message' as const, parentId: null, timestamp: new Date().toISOString() }
  const assistant = { role: 'assistant' as const, api: 'openai-completions' as const, provider: 'test',
    model: 'test', timestamp: 1, usage: emptyUsage() }
  const run = (text: string, steer = false, stopReason: 'stop' | 'length' = 'stop') => privateOutcome([
    { ...base, id: '1', message: user('安排提醒') },
    { ...base, id: '2', message: { ...assistant, stopReason: 'toolUse', content: [{ type: 'text', text }] } },
    { ...base, id: '3', message: { role: 'toolResult', toolCallId: 'a', toolName: 'oneiron_wakeup',
      content: [], isError: false, timestamp: 2 } },
    ...(steer ? [{ ...base, id: '4', message: user('补充') }] : []),
    { ...base, id: '5', message: { ...assistant, stopReason, content: [] } }
  ], new WeakSet(), new BotTurn(), true, false)
  expect(run('好的')).toMatchObject({ status: 'completed', output: '好的' })
  expect(run('好的', true).error).toBe(missingReply)
  expect(run('[[PASS]]').error).toBe(missingReply)
  expect(run('[[NEXT:1]]').error).toBe(missingReply)
  expect(run('好的', false, 'length').status).toBe('failed')
})

it('requires a confirmed action or an explicit tool-only plan and keeps mixed receipts separate', () => {
  const base = { type: 'message' as const, parentId: null, timestamp: new Date().toISOString() }
  const assistant = { role: 'assistant' as const, api: 'openai-completions' as const, provider: 'test',
    model: 'test', timestamp: 1, usage: emptyUsage() }
  const name = ONEIRON_TOOLS.wakeup
  const call = (id: string, operation: string, failed = false): SessionEntry[] => [
    { ...base, id, message: { ...assistant, stopReason: 'toolUse',
      content: [{ type: 'toolCall', id, name, arguments: { operation } }] } },
    { ...base, id: id + '-reply', message: { role: 'toolResult', toolCallId: id, toolName: name,
      content: [], isError: failed, timestamp: 2 } }
  ]
  const run = (entries: SessionEntry[], toolsOnly = false) => privateOutcome([...entries,
    { ...base, id: 'last', message: { ...assistant, stopReason: 'stop', content: [] } }
  ], new WeakSet(), Object.assign(new BotTurn(), { toolsOnly }), true, false)
  const lookup = call('a', 'list'), scheduled = call('b', 'schedule')
  expect(run(lookup).error).toBe(missingReply)
  expect(run(lookup, true).status).toBe('completed')
  expect(run([...lookup, ...scheduled]).status).toBe('completed')
  expect(run([...scheduled, { ...base, id: 'new', message: user('再查一次') }]).error).toBe(missingReply)
  for (const extra of [call('c', 'cancel', true), call('d', 'cancel').slice(0, 1)]) {
    expect(run([...scheduled, ...extra], true)).toMatchObject({ status: 'failed',
      error: expect.stringContaining('部分完成'), tools: { names: [name], incomplete: [name] } })
  }
})

it('distinguishes a completed tool from a failed call after steering', () => {
  const base = { type: 'message' as const, parentId: null, timestamp: new Date().toISOString() }
  const result = { role: 'toolResult' as const, toolCallId: 'a', toolName: 'read', content: [], isError: false, timestamp: 2 }
  const entries: SessionEntry[] = [
    { ...base, id: '1', message: result },
    { ...base, id: '2', message: user('补充') },
    { ...base, id: '3', message: { ...result, toolCallId: 'b', toolName: ONEIRON_TOOLS.group, isError: true } }
  ]
  expect(toolReceipts(entries)).toEqual({ used: true, succeeded: true, complete: false, names: [], actions: [], incomplete: [ONEIRON_TOOLS.group] })
})

it('links proactive contact to the published entry and respects a pause', async () => {
  const sent: string[] = []
  const publish = (text: string) => { sent.push(text); return 'entry' }
  expect(await publishInitiative('稍后', true, publish)).toEqual({ spoken: false })
  expect(await publishInitiative('你好', false, publish)).toMatchObject({
    spoken: true, receipt: { id: 'entry', person: 'user', text: '你好' }
  })
  expect(sent).toEqual(['你好'])
})

it('keeps a confirmed wake action without publishing an invalid model report', async () => {
  const { branch, calls } = await round('direct', false, { wake: true, wakeWithoutSummary: true })
  expect(branch.map(entry => entry.id)).toEqual(['u1', 'a1'])
  expect(calls).toContainEqual(expect.objectContaining({ action: 'activity',
    run: expect.objectContaining({ role: 'wakeup', status: 'completed', output: expect.stringContaining(ONEIRON_TOOLS.wakeup) }) }))
})

it('retains only the published SDK message from a direct wake', async () => {
  const { branch, calls } = await round('direct', false, { wake: true })
  expect(branch[0]).toMatchObject({ id: 'reply-0', message: { content: [{ text: '提醒你喝水' }] } })
  expect(calls.filter(op => op.action === 'retain')).toMatchObject([
    { entries: [{ id: 'reply-0', role: 'assistant', text: '提醒你喝水' }] }
  ])
})

it('keeps the Bot window free of summaries without changing worker or project compaction', () => {
  const settings = SettingsManager.inMemory({ compaction: { enabled: true } })
  const bot = botSessionSettings(settings)
  expect(bot.getCompactionSettings().enabled).toBe(false)
  expect(settings.getCompactionSettings().enabled).toBe(true)
  const messages: ContextEvent['messages'] = [
    { role: 'system', content: 'rules', timestamp: 0 },
    ...Array.from({ length: 35 }, (_, i) => user(String(i))),
    { role: 'compactionSummary', summary: 'old', timestamp: 1, tokensBefore: 100 },
    { role: 'branchSummary', summary: 'branch', timestamp: 1, fromId: null }
  ]
  expect(botContext(messages)).toEqual([messages[0], ...messages.slice(4, 36)])
  expect(messages).toHaveLength(38)
  const answer: ContextEvent['messages'][number] = { role: 'assistant', api: 'openai-completions', provider: 'test',
    model: 'test', content: [], usage: emptyUsage(), timestamp: 1, stopReason: 'stop' }
  const turns = [user('old'), answer, user('keep'), answer, user('latest')]
  expect(botContext(turns, { contextTurns: 2, contextTokens: 128_000 })).toEqual(turns.slice(2))
})

it('drops an oversized previous turn but retains the current user and live tools', () => {
  const long = user('x'.repeat(80000))
  const result = { role: 'toolResult', toolCallId: 'a', toolName: 'read', content: [], isError: false, timestamp: 2 } as const
  expect(botContext([long, user('now')], { contextTurns: 32, contextTokens: 16_000 })).toEqual([user('now')])
  expect(botContext([user('before'), long, { ...result, content: [] }], { contextTurns: 32, contextTokens: 16_000 })).toEqual([long, result])
})

it.each(['direct', 'cognition'] as const)('appends separate private replies in one %s turn', async mode => {
  const { branch, actionPrompt } = await round(mode, false, { answer: '先说一句\n[[NEXT:0]]\n再说一句', noEmbedding: true })
  expect(actionPrompt).toContain('[[NEXT:')
  expect(branch.slice(1)).toMatchObject([
    { id: 'a1', message: { content: [{ text: '先说一句' }] } },
    { id: 'reply-2', message: { content: [{ text: '再说一句' }], usage: emptyUsage() } }
  ])
})

it('splits only at real line boundaries across private text blocks', async () => {
  const answer = ['甲', '[[NEXT]]', '乙\n[[NE', 'XT]]\n丙']
  const { branch } = await round('direct', false, { answer, noEmbedding: true })
  expect(branch.slice(1)).toMatchObject([
    { message: { content: [{ text: '甲[[NEXT]]乙' }] } },
    { message: { content: [{ text: '丙' }] } }
  ])
})

it.each(['length', 'aborted', 'error'] as const)('keeps only visible private content on %s', async stopReason => {
  const suffix = stopReason === 'length' ? '[[NEXT:1.' : '[[NEXT:0]]\n尚未发送'
  const { branch } = await round('direct', false, { answer: '已经显示\n' + suffix, stopReason, noEmbedding: true })
  expect(branch.slice(1)).toMatchObject([{ message: { stopReason, content: [{ text: '已经显示' }] } }])
})

async function round(mode: 'direct' | 'cognition', search: boolean,
  options: { pendingPlan?: boolean; wake?: boolean; wakeWithoutSummary?: boolean; compact?: boolean; fail?: boolean; people?: Client; offlineMind?: boolean; count?: number; interval?: number; budget?: number
    auto?: boolean; modelMemory?: boolean; request?: boolean | number[]; aborted?: boolean; change?: boolean; noEmbedding?: boolean
    images?: NonNullable<SubagentTask['botStage']>['images']; textOnly?: boolean; textPerception?: boolean
    questions?: string[]; reviewImages?: boolean; perception?: string; customFormat?: string; thinking?: string; thinkingFormat?: string; mood?: boolean; contacts?: boolean
    onReview?: (task: SubagentTask) => Promise<void>; onAction?: (index: number) => Promise<void>
    answer?: string | string[]; stopReason?: 'length' | 'aborted' | 'error'; afterUser?: ContextEvent['messages'] } = {}) {
  const home = await mkdtemp(join(tmpdir(), 'bot-turn-'))
  try {
    await mkdir(join(home, 'runtime'))
    const model = { provider: 'fixture', id: 'example', input: options.textOnly ? ['text'] : ['text', 'image'] }
    const settings = botSettings(mode)
    if (options.textPerception) settings.models.understanding = { provider: 'fixture', id: 'text' }
    if (options.offlineMind) {
      settings.mind = { ...toolMind, memory: false }
      settings.persona = '休眠的设定'
    }
    if (options.mood) settings.mind = { ...toolMind, mood: true }
    if (options.people || options.contacts) {
      settings.mind = { ...toolMind, ...settings.mind, people: true, network: true }
      settings.userName = '长乐'
    }
    settings.contextTurns = options.interval ?? settings.contextTurns
    settings.contextTokens = options.budget ?? settings.contextTokens
    if (mode === 'direct') settings.memoryProfile.model = model
    if (options.auto !== undefined) settings.autoMemory = options.auto
    if (options.modelMemory !== undefined) settings.modelMemory = options.modelMemory
    if (options.customFormat) {
      settings.customStages.enabled = true
      settings.customStages.stages.understanding = { prompt: '只摘录原话', outputSchema: options.customFormat }
    }
    if (options.thinkingFormat) {
      settings.customStages.enabled = true
      settings.customStages.stages.decision.outputSchema = options.thinkingFormat
    }
    const bot = { name: '呱呱', instructions: '个人指令', rule: '规则', model, settings, cwd: home, tools: [], embedding: options.noEmbedding ? null : {}, projects: [] }
    const calls: BotOperation[] = []
    const hooks: Record<string, (...args: any[]) => any> = {}
    const stages: Record<string, any> = {}
    const reviews: { turn: BotTurnEntry[]; tasks?: string[] }[] = []
    let perception: SubagentTask['botStage'], thinking: SubagentTask['botStage'], actionPrompt: string | undefined
    const runtime = await createBotRuntime(async op => {
      calls.push(op)
      if (op.action === 'profile' && options.pendingPlan) return { ...bot, wakeup: { enabled: true,
        plans: [{ id: 'water', intent: '提醒喝水', at: Date.now() + 60000 }] } }
      if (op.action === 'profile') return options.wake ? { ...bot, wakeup: { enabled: true } } : bot
      if (op.action === 'wake.claim') return { id: op.id, at: Date.now(), intent: '喝水提醒' }
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return options.people ? cognitionContext(options.people, bot, op.query) :
        { social: [], strategy: [], character: [], revision: 0 }
      if (op.action === 'people' && options.people) return observe(options.people, { name: bot.name, userName: settings.userName }, settings.mind!, op)
      if (op.action === 'retain') return { meter: [], error: options.fail ? 'fixture failure' : undefined }
      if (op.action === 'recall') return [{ id: op.query === 'specific' ? 'extra' : 'match', content: '用户喜欢蓝色', revision: 1 }]
    }, join(home, 'sessions', 'bot.jsonl'), () => ({ model, agent: { state: { messages: [] } }, sessionManager: ctx.sessionManager,
      getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx } } as any), () => ({ getModel: (_: string, id: string) => id === 'text' ? { ...model, id, input: ['text'] } : model } as any),
    async task => {
      stages[task.name] = JSON.parse(task.task)
      if (task.botWakeup && options.wakeWithoutSummary) {
        task.workerSession!.appendMessage({ role: 'assistant', api: 'openai-completions', provider: 'test', model: 'test',
          stopReason: 'toolUse', usage: emptyUsage(), timestamp: 1,
          content: [{ type: 'toolCall', id: 'w', name: ONEIRON_TOOLS.wakeup, arguments: { operation: 'schedule' } }] })
        task.workerSession!.appendMessage({ role: 'toolResult', toolCallId: 'w', toolName: ONEIRON_TOOLS.wakeup,
          content: [], isError: false, timestamp: 2 })
        return { name: task.name, status: 'completed', text: '{"message":"未核实的消息"}' }
      }
      if (task.botWakeup) return { name: task.name, status: 'completed',
        answeredBy: { api: 'openai-completions', provider: model.provider, model: model.id },
        text: JSON.stringify({ summary: '已到时间', message: '提醒你喝水' }) }
      if (task.name === 'memory') {
        reviews.push(stages.memory)
        await options.onReview?.(task)
      }
      if (task.name === 'understanding') perception = task.botStage
      if (task.name === 'decision') thinking = task.botStage
      if (task.name === 'understanding' && search) {
        const tool = runtime.tools.find(t => t.name === ONEIRON_TOOLS.memorySearch)!
        await tool.execute('search', { query: 'specific' }, undefined, undefined, {} as any)
      }
      if (task.name === 'understanding' && stages.understanding.priorDecision) {
        return { name: task.name, status: 'completed', text: JSON.stringify({ dialogue: [stages.understanding.user] }) }
      }
      if (task.name === 'decision' && stages.decision.understanding.includes('暂停整理')) {
        return { name: task.name, status: 'completed', text: '{"goal":"停止操作"}' }
      }
      if (options.questions && task.name === 'decision') {
        const perceptionRequest = options.questions.shift()
        if (perceptionRequest) return { name: task.name, status: 'completed',
          text: JSON.stringify({ perceptionRequest, reviewImages: options.reviewImages, contacts: { people: [{ id: 'discard' }] }, memoryRequest: 'discard' }) }
      }
      if (task.name === 'understanding' && stages.understanding.perceptionRequest) {
        expect(stages.understanding.prior).toContain('原记录')
        return { name: task.name, status: 'completed', text: JSON.stringify({
          dialogue: ['补查结果' + stages.understanding.perceptionRequest], memoryIds: ['extra']
        }) }
      }
      if (options.people && task.name === 'decision') {
        const contacts = stages.decision.understanding.includes('介绍') ? {
          people: [{ id: 'visitor', name: '未央', expectation: '等待介绍' }],
          links: [{ from: 'self', to: 'visitor', label: '待介绍', status: 'proposed' },
            { from: 'user', to: 'visitor', label: '介绍人', status: 'reported' }]
        } : {}
        return { name: task.name, status: 'completed', text: JSON.stringify({ goal: '认识新朋友', contacts }) }
      }
      const text = task.name === 'memory' ? JSON.stringify(options.change
        ? [{ operation: 'remember', content: '喜欢蓝色', confidence: 95, weight: 80 }] : [])
        : task.name === 'understanding' ? options.perception ?? JSON.stringify({ memoryIds: ['match', 'extra'], dialogue: options.people ? [stages.understanding.user] : [] })
        : options.thinking ?? JSON.stringify({ goal: '回应问候' })
      return { name: task.name, status: 'completed', text }
    }, home, [], () => true)
    await runtime.extension({ appendEntry() {}, on: (key: string, fn: any) => { hooks[key] = fn },
      getActiveTools: () => options.pendingPlan ? [ONEIRON_TOOLS.wakeup] : [], setActiveTools: () => {} } as any)
    const mediaHooks: typeof hooks = {}
    if (options.textPerception) await mediaExtension(home, runtime.perceptionMedia)({
      on: (key: string, fn: any) => { mediaHooks[key] = fn }
    } as any)
    const branch: { id: string; type: string; message: unknown }[] = []
    const ctx = { abort: () => {}, isIdle: () => true, sessionManager: { getBranch: () => branch, getSessionId: () => 'sid',
      appendMessage(message: unknown) {
        const id = 'reply-' + branch.length
        branch.push({ type: 'message', id, message })
        return id
      },
      getLeafId: () => branch.at(-1)?.id ?? null }, ui: { notify: () => {} } }
    const request = runtime.tools.find(t => t.name === ONEIRON_TOOLS.memoryRequest)
    const requestHidden = request?.prepareLoadout?.({} as any)?.hiddenDeclarations?.includes(ONEIRON_TOOLS.memoryRequest) ?? false
    if (options.wake) expect(await runtime.wake('water')).toBe('completed')
    let projected
    for (let i = 1; i <= (options.count ?? 1); i++) {
      const prompt = options.people ? (i === 1 ? '呱呱！我要给你介绍一个新朋友哦，他的名字叫未央，怎么样' : '还记得未央吗？') : 'hello'
      const priorCalls = calls.length
      const routed = await mediaHooks.input?.({ text: prompt, images: options.images }, { ...ctx, model })
      actionPrompt = (await hooks.before_agent_start!({ messageType: 'user', prompt: routed?.text ?? prompt,
        images: routed?.images ?? options.images }, ctx)).systemPrompt
      // Preflight reads the new profile. A previous memory child can still publish activity.
      const profile = calls.findLastIndex(op => op.action === 'profile')
      expect(profile).toBeGreaterThanOrEqual(priorCalls)
      expect(calls.slice(profile).some(op => op.action === 'recall' || (op.action === 'activity' && op.run.role !== 'memory'))).toBe(false)
      await hooks.agent_start!({}, ctx)
      await hooks.message_start!({ message: user(prompt) }, ctx)
      for (const message of options.afterUser ?? []) await hooks.message_start!({ message }, ctx)
      await options.onAction?.(i)
      projected = hooks.context!({ messages: [...branch.map(entry => entry.message), user(prompt), ...options.afterUser ?? []] })
      if (options.request === true || (Array.isArray(options.request) && options.request.includes(i))) {
        await request!.execute('request', { task: '记下偏好' }, undefined, undefined, {} as any)
      }
      const local = { streamFunction: (..._args: unknown[]): any => { throw new Error('unexpected action request') } }
      runtime.bindPrivateStream(local)
      const message = options.thinking === '{"endTurn":true}' ? await local.streamFunction(model, {}).result()
        : { role: 'assistant', content: [options.answer ?? '收到'].flat().map(text => ({ type: 'text', text })),
        stopReason: options.stopReason ?? 'stop', usage: emptyUsage() }
      const replacement = await hooks.message_end!({ message }, ctx)
      if (replacement) Object.assign(message, replacement.message)
      branch.push({ type: 'message', id: 'u' + i, message: user(options.people ? prompt : '我喜欢蓝色') },
        { type: 'message', id: 'a' + i, message })
      await hooks.turn_end!({ message }, ctx)
      await hooks.agent_settled!({ aborted: options.aborted }, ctx)
    }
    let result, repeated
    if (options.compact) {
      result = await runtime.compact()
      if (!options.fail) repeated = await runtime.compact()
      const next = 'next'
      await hooks.before_agent_start!({ messageType: 'user', prompt: next }, ctx)
      await hooks.agent_start!({}, ctx)
      projected = hooks.context!({ messages: [...branch.map(e => e.message), user(next)] })
    }
    await hooks.session_shutdown!()
    const current = projected.messages.findLast((message: { role: string }) => message.role === 'user')
    const action = JSON.parse(current.content.split('\n\n')[0])
    return { branch, calls, stages, projected, result, repeated, reviews, perception, thinking, action, actionPrompt, requestHidden }
  } finally { await rm(home, { recursive: true, force: true }) }
}

dbTest('remembers an introduction without claiming contact or requiring an embedding call', async db => {
  const options = { people: db, noEmbedding: true }
  const { calls, stages } = await round('cognition', false, { ...options, count: 2 })
  expect(calls.filter(op => op.action === 'people')[0]).toMatchObject({ source: { turn: 'u1' } })
  expect(stages.decision.contacts).toEqual(stages.understanding.contacts)
  expect(stages.understanding.contacts.people).toMatchObject([
    { name: '呱呱' }, { name: '长乐' }, { name: '未央', met: false, expectation: '等待介绍' }
  ])
  expect(stages.understanding.contacts.links).toMatchObject([
    { from: 'self', to: 'p1', status: 'proposed' }, { from: 'user', to: 'p1', status: 'reported' }
  ])
  expect(calls.some(c => c.action === 'recall')).toBe(false)
  expect((await round('cognition', false, { ...options, aborted: true })).calls.some(c => c.action === 'people')).toBe(false)
})

it('formats local conversation minutes without changing the source clock', () => {
  const date = new Date(2026, 5, 18, 0, 5, 27, 482)
  const line = { text: '00:05:27', time: date.getTime() }
  expect(localTime(date)).toBe('2026年6月18日 星期四 00:05')
  expect(localTime(date, true)).toBe('2026年6月18日 星期四 00:05:27')
  expect(dialogueTime([line])).toEqual([{ text: line.text, time: localTime(date) }])
  expect(line.time).toBe(date.getTime())
})

it('reads local seconds on demand without another perception model call', async () => {
  const result = await round('cognition', false, { questions: ['localTimeSeconds'],
    perception: '{"dialogue":["原记录"]}', thinking: '{"goal":"报时"}' })
  expect(result.stages.understanding.currentTime).toMatch(/ 星期. \d\d:\d\d$/)
  expect(result.stages.decision.currentTime).toMatch(/ 星期. \d\d:\d\d:\d\d$/)
  expect(result.stages.decision.understanding).toContain('本机时间：' + result.stages.decision.currentTime)
  expect(result.action.currentTime).toMatch(/ 星期. \d\d:\d\d:\d\d$/)
  expect(result.actionPrompt).toContain('已授权的联网工具')
  expect(result.calls.filter(c => c.action === 'activity' && c.run.role === 'understanding' && c.run.status === 'running')).toHaveLength(1)
})

it('delivers private originals through text perception to visual thinking without leaking the marker', async () => {
  const images = ['first', 'second'].map(data => ({ type: 'image' as const, mimeType: 'image/png', data }))
  const result = await round('cognition', false, { images, textPerception: true })
  expect(result.perception?.images).toBeUndefined()
  expect(result.thinking?.images).toEqual(images)
  expect(result.stages.understanding.user).toContain('思考直接查看')
  expect(result.calls.find(c => c.action === 'recall')!.query).not.toContain('[媒体 ')
})

it.each([true, false])('keeps both pictures in order through a recheck for vision-capable thinking (text only: %s)', async textOnly => {
  const images = ['first', 'second'].map(data => ({ type: 'image' as const, mimeType: 'image/png', data }))
  const result = await round('cognition', false, { images, textOnly, questions: ['甲'],
    perception: '{"dialogue":["原记录"]}', thinking: '{"goal":"核图"}' })
  expect(result.perception?.images).toBeUndefined()
  expect(result.thinking?.images).toBe(textOnly ? undefined : images)
  expect(result.stages.decision.understanding).toContain('补查结果甲')
  expect(JSON.stringify(result.stages.decision)).not.toMatch(/first|second/)
})

it('restores perception pictures for explicit visual review and keeps seconds in the later record', async () => {
  const images = [{ type: 'image' as const, mimeType: 'image/png', data: 'picture' }]
  const result = await round('cognition', false, { images, reviewImages: true, questions: ['localTimeSeconds', '甲'],
    perception: '{"dialogue":["原记录"]}', thinking: '{"goal":"核图"}' })
  expect(result.perception?.images).toBe(images)
  expect(result.thinking?.images).toBe(images)
  const now = result.stages.understanding.currentTime
  expect(now).toMatch(/ 星期. \d\d:\d\d:\d\d$/)
  expect(result.stages.decision.currentTime).toBe(now)
  expect(result.calls.some(c => c.action === 'activity' && c.run.output?.includes('当前时间：' + now))).toBe(true)
})

it('rechecks twice before one action, accumulating notes and unique memories without applying provisional edits', async () => {
  const result = await round('cognition', true, { contacts: true, questions: ['甲', '乙'],
    perception: '{"dialogue":["原记录"],"memoryIds":["match"]}', thinking: '{"goal":"最终方案"}' })
  expect(result.stages.decision.understanding).toMatch(/原记录[\s\S]*补查结果甲[\s\S]*补查结果乙/)
  expect(result.stages.decision.memorySearchResults.map((f: { id: string }) => f.id)).toEqual(['match', 'extra'])
  expect(result.action.decision).toContain('最终方案')
  expect(JSON.stringify(result.action)).not.toMatch(/补查结果|原记录|discard/)
  expect(result.calls.filter(c => c.action === 'people')).toMatchObject([{ update: {} }])
  expect(result.calls.filter(c => c.action === 'activity' && c.run.role === 'action' && c.run.status === 'running')).toHaveLength(1)
})

it('keeps all three stages but skips memory and inactive personality input', async () => {
  const { calls, stages, projected } = await round('cognition', true, { offlineMind: true, interval: 1 })
  expect(stages.understanding).toBeDefined()
  expect(stages.decision).toBeDefined()
  expect(JSON.stringify([stages, projected])).not.toMatch(/休眠的设定|memorySearchResults|botState/)
  expect(calls.filter(c => ['recall', 'commit', 'learn', 'reflect'].includes(c.action))).toEqual([])
  expect(stages.memory).toBeUndefined()
})

it('ends private cognition after a targeted check without an action or a reply in memory', async () => {
  const result = await round('cognition', false, { interval: 1, auto: true, questions: ['甲'],
    perception: '{"dialogue":["原记录"]}', thinking: '{"endTurn":true}' })
  expect(result.calls.filter(c => c.action === 'activity' && c.run.role === 'action')).toEqual([])
  expect(result.stages.memory.turn.map((m: BotTurnEntry) => m.role)).toEqual(['user'])
  expect(result.action).toEqual({ endTurn: true })
})

it('passes selected perception facts only to thinking and keeps the complete record for status', async () => {
  const perception = JSON.stringify({ time: ['昨天'], dialogue: ['用户提到颜色'], memoryIds: ['extra', 'unknown'], reply: '为您推荐蓝色' })
  const result = await round('cognition', true, { perception })
  const input = result.stages.understanding
  expect(Object.keys(input).sort()).toEqual(['currentTime', 'memorySearchResults', 'outputFormat', 'recentDialogue', 'user'])
  expect(result.perception).toMatchObject({ perception: true, memorySearch: true, systemPrompt: expect.stringContaining('将感知结果交给思考代理') })
  const notes = '时间线索：昨天\n对话：用户提到颜色'
  expect(input.currentTime).toMatch(/ 星期. \d\d:\d\d$/)
  expect(result.action.currentTime).toMatch(/ 星期. \d\d:\d\d$/)
  expect(result.stages.decision).toMatchObject({ currentTime: input.currentTime, understanding: notes })
  expect(result.stages.decision.memorySearchResults).toMatchObject([{ id: 'extra' }])
  expect(JSON.stringify(result.stages.decision).match(/用户喜欢蓝色/g)).toHaveLength(1)
  expect(result.action).not.toHaveProperty('memorySearchResults')
  expect(result.action).not.toHaveProperty('understanding')
  const output = `当前时间：${input.currentTime}\n${notes}\n记忆 [extra]：用户喜欢蓝色`
  expect(result.calls).toContainEqual(expect.objectContaining({ action: 'activity', run: expect.objectContaining({ role: 'understanding', output }) }))
  const plain = await round('cognition', false, { perception: '你好，我来帮你！', noEmbedding: true })
  expect(plain.stages.decision.understanding).toBe('')
  expect(plain.calls).toContainEqual({ action: 'activity', run: expect.objectContaining({
    role: 'understanding', status: 'failed', error: expect.stringContaining('JSON')
  }) })
  expect(plain.perception).toMatchObject({ memorySearch: false })
})

it('only closes the pending reminder when the private action actually delivers the proposed text', async () => {
  const thinking = JSON.stringify({ goal: '提醒喝水', psyche: { planReviews: [{ id: 'water', evidence: '喝水啦' }] } })
  for (const answer of ['喝水啦', '稍后提醒你']) {
    const { stages, calls } = await round('cognition', false, { pendingPlan: true, thinking, answer })
    expect(stages.decision.pendingPlans).toMatchObject([{ id: 'water', intent: '提醒喝水' }])
    const edits = calls.filter(op => op.action === 'wakeup')
    expect(edits).toHaveLength(answer === '喝水啦' ? 1 : 0)
    if (edits.length) expect(edits[0]?.edit).toMatchObject({ id: 'water', operation: 'complete' })
  }
})

it('hands the action agent a plan and current mood without a draft answer or social updates', async () => {
  const contacts = { people: [{ id: 'user', name: '长乐' }] }
  const thinking = JSON.stringify({ intent: '查询', goal: '核对本地资料', constraints: ['只读'], steps: ['查看记录'], questions: ['日期范围'],
    reply: '已经检查完毕', contacts, botStateUpdate: { emotion: '好奇' } })
  const result = await round('cognition', false, { thinking, mood: true, contacts: true, count: 2,
    perception: JSON.stringify({ dialogue: ['提过颜色'], memoryIds: [] }) })
  expect(result.thinking).toMatchObject({ memorySearch: false, systemPrompt: expect.stringContaining('输出行动方案和必要依据') })
  expect(result.stages.decision.outputFormat).toContain('contacts')
  expect(result.stages.decision.outputFormat).toContain('botStateUpdate')
  expect(result.stages.understanding.recentDialogue[0].text).toBe('我喜欢蓝色')
  expect(result.stages.understanding.recentDialogue[0].time).toMatch(/ 星期. \d\d:\d\d$/)
  expect(result.stages.decision).not.toHaveProperty('recentDialogue')
  expect(result.projected.messages).toHaveLength(1)
  expect(JSON.stringify([result.projected, result.stages.decision])).not.toMatch(/我喜欢蓝色|hello/)
  const plan = '意图：查询\n目标：核对本地资料\n约束：只读\n执行指令：查看记录\n待确认：日期范围'
  expect(result.action.decision).toBe(plan)
  expect(result.action.botState).toMatchObject({ emotion: '好奇', state: '良好' })
  expect(result.action).not.toHaveProperty('memorySearchResults')
  expect(JSON.stringify(result.action)).not.toMatch(/已经检查完毕|长乐|botStateUpdate|提过颜色/)
  expect(result.actionPrompt).toContain('根据工具回执在内部核验结果')
  expect(result.actionPrompt).toContain('最终只输出 [[PASS]]')
  expect(result.stages.decision.outputFormat).toContain('纯聊天可省略')
  expect(result.actionPrompt).toContain('以 decision 中的目标为准')
  expect(result.actionPrompt).toContain('明确要求逐字发送的内容照原文发送')
  expect(result.actionPrompt).toContain('跳过已完成的步骤')
  expect(result.calls).toContainEqual({ action: 'people', update: contacts, source: { turn: 'u2' } })
  expect(result.calls).toContainEqual(expect.objectContaining({ action: 'activity', run: expect.objectContaining({ role: 'decision', output: plan }) }))
})

it('reports an action opt-out as missing text and requires a receipt for tools-only plans', async () => {
  const result = await round('cognition', false, { thinking: '{"goal":"安排提醒","toolsOnly":true}', answer: '[[PASS]]' })
  expect(result.action.toolsOnly).toBe(true)
  expect(JSON.stringify(result.branch)).not.toContain('[[PASS]]')
  expect(result.calls).toContainEqual(expect.objectContaining({ action: 'activity',
    run: expect.objectContaining({ role: 'action', status: 'failed' }) }))
})

it('skips private proposals and memory extraction after a missing action reply', async () => {
  const { calls, reviews } = await round('cognition', false, { contacts: true, auto: true, interval: 1, answer: '' })
  expect(calls.some(op => op.action === 'people')).toBe(false)
  expect(reviews).toEqual([])
})

it('keeps a failed worker result visible to action alongside the plan', async () => {
  const toolName = ONEIRON_TOOLS.sessions
  const afterUser: ContextEvent['messages'] = [
    { role: 'assistant', api: 'openai-completions', provider: 'test', model: 'test', timestamp: 2, usage: emptyUsage(),
      stopReason: 'toolUse', content: [{ type: 'toolCall', id: 'call', name: toolName, arguments: { operation: 'result', session: 'w' } }] },
    { role: 'toolResult', toolCallId: 'call', toolName, isError: false, timestamp: 3,
      content: [{ type: 'text', text: JSON.stringify({ session: 'w', status: 'settled', state: 'failed', output: '读取失败' }) }] }
  ]
  const { projected, actionPrompt, action } = await round('cognition', false, { afterUser, thinking: '{"steps":["核对文件"]}' })
  expect(actionPrompt).toContain(`${toolName}（operation: result）`)
  expect(action.decision).toBe('执行指令：核对文件')
  expect(JSON.parse(projected.messages[0].content)).toEqual(action)
  expect(projected.messages.slice(1)).toEqual(afterUser)
  const steered = await round('cognition', false, { afterUser: [...afterUser, user('暂停整理')], budget: 1 })
  expect(steered.action.decision).toBe('目标：停止操作')
  expect(steered.projected.messages.slice(1, -1)).toEqual(afterUser)
  expect(JSON.stringify(steered.projected)).not.toMatch(/暂停整理|hello/)
})

it('accepts explicitly empty stage fields without reporting a parse failure', async () => {
  const { calls } = await round('cognition', false, { perception: '{"dialogue":[]}', thinking: '{"steps":[]}' })
  for (const role of ['understanding', 'decision']) {
    expect(calls).toContainEqual({ action: 'activity', run: expect.objectContaining({ role, status: 'completed' }) })
  }
})

it('carries a semantic concern and a short-term change into the next ordinary decision only', async () => {
  const psyche = { affect: { curiosity: 9 }, motive: { kind: '跟进', topic: '首演', note: '想知道首演顺不顺利' } }
  const { stages, action } = await round('cognition', false, { count: 2, thinking: JSON.stringify({ goal: '问好', psyche }) })
  expect(stages.decision.psyche.affect.curiosity).toBeCloseTo(55 + 3 * Math.tanh(9 / 6), 1)
  expect(stages.decision.psyche.windows[0].speakers[0].thoughts[0]).toMatchObject(psyche.motive)
  expect(JSON.stringify(action)).not.toContain('首演')
})

it('drops free-form draft replies from default thinking and preserves explicit custom formats', async () => {
  const plain = await round('cognition', false, { thinking: '我来帮你查好了！' })
  expect(plain.action.decision).toBe('')
  expect(plain.calls).toContainEqual({ action: 'activity', run: expect.objectContaining({
    role: 'decision', status: 'failed', error: expect.stringContaining('JSON')
  }) })
  expect(plain.projected.messages[0].content).not.toContain('hello')
  const custom = await round('cognition', false, { customFormat: '逐行摘录', perception: '用户：hello',
    thinkingFormat: '单行方案', thinking: '用英语问候' })
  expect(custom.stages.understanding.outputFormat).toBe('逐行摘录 选中记忆的编号列入 memoryIds。')
  for (const role of ['understanding', 'decision']) {
    expect(custom.calls).toContainEqual({ action: 'activity', run: expect.objectContaining({ role, status: 'completed' }) })
  }
  expect(custom.stages.decision).toMatchObject({ understanding: '用户：hello', outputFormat: '单行方案' })
  expect(custom.action.decision).toBe('用英语问候')
  expect(JSON.stringify(custom.action)).not.toContain('hello')
})

it('recalls before perception and shares additional searches with thinking only', async () => {
  const plain = await round('cognition', false)
  expect(plain.calls.filter(c => c.action === 'recall')).toEqual([{ action: 'recall', query: 'hello' }])
  const { calls, stages, projected } = await round('cognition', true)
  expect(calls.filter(c => c.action === 'recall')).toEqual([{ action: 'recall', query: 'hello' }, { action: 'recall', query: 'specific' }])
  expect(stages.understanding.memorySearchResults).toMatchObject([{ id: 'match' }])
  expect(stages.decision.memorySearchResults).toMatchObject([{ id: 'match' }, { id: 'extra' }])
  expect(projected.messages[0].content).not.toContain('extra')
  expect((await round('direct', false)).calls.filter(c => c.action === 'recall')).toEqual([{ action: 'recall', query: 'hello' }])
})

it('runs one optional post-turn review, commits only changes and keeps manual requests', async () => {
  const run = (options: Parameters<typeof round>[2]) => round('cognition', false, { interval: 1, ...options })
  expect((await run({ auto: false })).stages.memory).toBeUndefined()
  expect(botSettings('cognition').autoMemory).toBe(true)
  const legacy = await run({ auto: false, request: true })
  expect(legacy.requestHidden).toBe(false)
  expect(legacy.stages.memory.tasks).toEqual(['记下偏好'])
  const manual = await run({ auto: false, modelMemory: false })
  expect(manual.requestHidden).toBe(true)
  expect(manual.reviews).toEqual([])
  expect((await run({ auto: true, aborted: true })).stages.memory).toBeUndefined()
  expect((await run({ auto: true, noEmbedding: true })).stages.memory).toBeUndefined()
  const empty = await run({ auto: true })
  expect(empty.requestHidden).toBe(true)
  expect(empty.stages.memory.turn[0].text).toBe('我喜欢蓝色')
  expect(empty.calls.some(c => c.action === 'commit')).toBe(false)
  const saved = await run({ auto: true, change: true })
  expect(saved.calls.filter(c => c.action === 'commit')).toMatchObject([{ changes: [{ content: '喜欢蓝色' }] }])
})

it('merges a model request with a due batch and counts earlier requests without re-extracting them', async () => {
  const { reviews, actionPrompt, requestHidden } = await round('cognition', false,
    { auto: true, modelMemory: true, count: 4, interval: 3, request: [1, 3], compact: true })
  expect(requestHidden).toBe(false)
  expect(actionPrompt).not.toContain('无需申请')
  expect(reviews.map(({ tasks, turn }) => [tasks, turn.map(item => item.id)])).toEqual([
    [['记下偏好'], ['u1', 'a1']],
    [['记下偏好'], ['u2', 'a2', 'u3', 'a3']],
    [undefined, ['u4', 'a4']]
  ])
})

it.each(['direct', 'cognition'] as const)('batches %s at the configured turn count and extracts evicted turns early', async mode => {
  const run = async (count: number, budget?: number) => {
    const { calls, stages } = await round(mode, false, { count, interval: 3, budget })
    return mode === 'direct' ? calls.filter(c => c.action === 'retain').map(c => c.entries.map(e => e.id))
      : calls.filter(c => c.action === 'activity' && c.run.role === 'memory' && c.run.status === 'completed')
        .map(() => stages.memory.turn.map((e: { id: string }) => e.id))
  }
  expect(await run(2)).toEqual([])
  expect(await run(3)).toEqual([['u1', 'a1', 'u2', 'a2', 'u3', 'a3']])
  expect(await run(2, 1)).toEqual([['u1', 'a1']])
})

it.each(['direct', 'cognition'] as const)('flushes %s once and starts the next turn without prior dialogue', async mode => {
  const { result, repeated, stages, projected, calls } = await round(mode, false, { compact: true, count: 2, change: true, auto: false })
  expect(result).toBe('记忆提炼完成，近期窗口已重置。')
  expect(repeated).toBe('近期窗口已为空。')
  expect(projected.messages).toHaveLength(1)
  if (mode === 'direct') expect(calls.filter(op => op.action === 'retain')).toHaveLength(1)
  else {
    expect(stages.memory.turn.map((e: { id: string }) => e.id)).toEqual(['u1', 'a1', 'u2', 'a2'])
    expect(calls.filter(op => op.action === 'commit')).toHaveLength(1)
    expect(stages.understanding.recentDialogue).toEqual([])
    expect(stages.decision).not.toHaveProperty('recentDialogue')
  }
})

it('keeps the window on extraction failure or missing settings and skips already extracted turns', async () => {
  const failed = await round('direct', false, { compact: true, fail: true })
  expect(failed.result).toBe('记忆整理失败，近期窗口已保留。')
  expect(failed.projected.messages).toHaveLength(3)
  const disabled = await round('cognition', false, { compact: true, offlineMind: true })
  expect(disabled.result).toBe('请先开启长期记忆。')
  expect(disabled.projected.messages).toHaveLength(1)
  expect(disabled.stages.understanding.recentDialogue).not.toHaveLength(0)
  const done = await round('direct', false, { compact: true, interval: 1 })
  expect(done.calls.filter(op => op.action === 'retain')).toHaveLength(1)
  expect(done.result).toBe('没有待提炼的对话，近期窗口已重置。')
})

it('lets the next action run during a private review and keeps its recall out of perception', async () => {
  let release!: () => void, entered!: () => void
  const gate = new Promise<void>(resolve => { release = resolve })
  const started = new Promise<void>(resolve => { entered = resolve })
  let finished = false
  const result = await round('cognition', false, { interval: 1, count: 2, compact: true,
    async onReview(task) {
      if (JSON.parse(task.task).turn[0].id !== 'u1') return
      await task.botStage!.readEvidence!('specific')
      entered()
      await gate
      finished = true
    },
    async onAction(i) {
      if (i !== 2) return
      await started
      expect(finished).toBe(false)
      release()
    }
  })
  expect(finished).toBe(true)
  expect(result.reviews.map(review => review.turn.map(m => m.id))).toEqual([['u1', 'a1'], ['u2', 'a2']])
  expect(result.stages.understanding.memorySearchResults.map((m: { id: string }) => m.id)).toEqual(['match'])
})

it('reads pending worker answers and SDK calls, results and original images by batch after restart', async () => {
  const root = await mkdtemp(join(tmpdir(), 'memory-evidence-'))
  try {
    const path = join(root, 'batch.json')
    const image = { type: 'image' as const, mimeType: 'image/png', data: 'original' }
    const base = { type: 'message' as const, parentId: null, timestamp: '' }
    const branch: SessionEntry[] = [
      { ...base, id: 'u', message: { ...user(''), content: [image] } },
      { ...base, id: 'a', message: { role: 'assistant', api: 'openai-completions', provider: 'test',
        model: 'test', usage: emptyUsage(), timestamp: 1, stopReason: 'toolUse', content: [
          { type: 'thinking', thinking: 'private' }, { type: 'toolCall', name: 'read', id: 't', arguments: { path: 'photo' } }] } },
      { ...base, id: 'r', message: { role: 'toolResult', toolName: 'read', toolCallId: 't', isError: false, timestamp: 2,
        content: [{ type: 'text', text: 'result body' }, image], details: { internal: 'private' } } },
      { ...base, id: 'other', message: user('unrelated') }
    ]
    const records = branch.slice(0, 3)
    const workers = [{ session: 'worker-1', status: 'completed', text: 'worker answer' }]
    const turn = privateExperience(records, workers, ['bot:1'])
    expect(turn.users.map(row => row.id)).toEqual(['u'])
    expect(groupEvidence(turn.users[0]!, records, true).map(item => item.kind)).toEqual(['call', 'result'])
    expect(conversation(turn.users[0]!, 'reply', '')).toEqual(turn.users)
    expect(conversation(turn.users[0]!, 'reply', 'sent')[1]).toMatchObject({ parentId: 'u', text: 'sent' })
    const wake = wakeExperience('wake:p', { intent: 'read', summary: 'done' }, records, workers)
    expect(wake.entries).toMatchObject([{ id: 'wake:p', role: 'assistant' }])
    expect(wake.evidence.every(item => item.turn === 'wake:p')).toBe(true)
    await memoryBatch(path, true)('sid', branch, 0, 32, async () => { throw Error('early') },
      turn.entries, 'auto', [], turn.references())
    workers.length = 0
    const seen: string[] = []
    await memoryBatch(path, true)('sid', branch, 0, 32, async (entries, _, items) => {
      expect(entries.map(entry => entry.id)).toEqual(['u', 'a'])
      expect(entries[0]?.linkPeers).toEqual(['bot:1'])
      expect(JSON.stringify(items)).not.toMatch(/private|unrelated/)
      const { index, read } = evidenceReader(items, async () => { throw Error('unexpected recall') })
      expect(JSON.stringify(index)).not.toMatch(/original|photo|result body|worker answer/)
      for (const item of index) {
        const part = (await read(item.query)).content[0]!
        seen.push(part.type === 'image' ? part.data : part.text)
      }
    }, undefined, 'manual')
    expect(seen).toEqual(['original', '{"path":"photo"}', 'result body', 'original', 'worker answer'])
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('pages finished reviews newest first, including failures and empty changes, without copying source messages', async () => {
  const root = await mkdtemp(join(tmpdir(), 'memory-history-'))
  try {
    const turn = [{ id: 'input', role: 'user' as const, parentId: null, text: 'private input' }]
    const warnings: unknown[] = []
    const record = (run: Parameters<typeof trackExtraction>[2]) =>
      trackExtraction(root, { provider: 'fixture', id: 'test' }, run, error => warnings.push(error))
    expect(extractionPage(root, 0, 2).items).toEqual([])
    await record(async () => [{ operation: 'remember', content: 'blue', weight: 50, confidence: 90 }])(turn, false, [], 'batch')
    await record(async () => [])(turn, true, [], 'request')
    await expect(record(async () => { throw Error('fixture failure') })(turn, false, [], 'manual')).rejects.toThrow('fixture failure')
    expect(warnings).toEqual([])
    expect(extractionPage(root, 0, 2)).toMatchObject({ history: true, hasMore: true, items: [
      { trigger: 'manual', failure: 'fixture failure' }, { trigger: 'request', changes: [] }
    ] })
    const page = extractionPage(root, 2, 2)
    expect(page).toMatchObject({ hasMore: false, items: [{ turns: 1, messages: 1, trigger: 'batch',
      changes: [{ operation: 'remember', content: 'blue' }] }] })
    expect(JSON.stringify(page)).not.toContain('private input')
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('journals new turns during a slow review and removes only the completed batch', async () => {
  const root = await mkdtemp(join(tmpdir(), 'memory-queue-'))
  let release!: () => void, entered!: () => void
  const gate = new Promise<void>(resolve => { release = resolve })
  const started = new Promise<void>(resolve => { entered = resolve })
  try {
    const path = join(root, 'progress.json'), batch = memoryBatch(path, true)
    const branch = ['a', 'b'].map(id => ({ id, type: 'message' as const, parentId: null, timestamp: '', message: user(id) }))
    const turn = (id: string) => [{ id, role: 'user' as const, parentId: null, text: id }]
    const first = batch('sid', branch, 0, 3, async () => { entered(); await gate }, turn('a'), 'request')
    await started
    expect(await batch('sid', branch, 1, 3, async () => { throw Error('duplicate') }, turn('b'))).toBe(false)
    release()
    await first
    const seen: string[] = []
    await memoryBatch(path, true)('sid', branch, 0, 3, async entries => { seen.push(...entries.map(e => e.id)) }, undefined, 'manual')
    expect(seen).toEqual(['b'])
  } finally { release(); await rm(root, { recursive: true, force: true }) }
})

it('resumes pending SDK IDs across restarts and avoids counting an early prefix twice', async () => {
  const root = await mkdtemp(join(tmpdir(), 'memory-batch-'))
  try {
    const path = join(root, 'progress.json')
    const branch = ['1', '2', '3'].map(id => ({ id, type: 'message' as const, parentId: null, timestamp: '',
      message: user(id) }))
    const seen: string[][] = []
    for (const entry of branch) {
      const turn = [{ id: entry.id, role: 'user' as const, text: entry.id, parentId: null }]
      await memoryBatch(path)('sid', branch, entry.id === '1' ? 0 : 1, 3,
        async entries => { seen.push(entries.map(e => e.id)) }, turn)
    }
    expect(seen).toEqual([['1'], ['2', '3']])
    await memoryBatch(path)('sid', branch, 0, 3, async () => { throw Error('already extracted') }, undefined, 'manual')
    expect(await memoryBatch(path).start('sid', branch)).toBe(3)
    expect(await memoryBatch(path).start('sid', branch.slice(0, 2))).toBe(0)
  } finally { await rm(root, { recursive: true, force: true }) }
})
