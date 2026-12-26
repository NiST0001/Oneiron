import { mkdir, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { emptyUsage, type SubagentTask } from '../../../../src/main/agent/subagents'
import { memoryBatch } from '../../../../src/main/bots/memory-batch'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { observe } from '../../../../src/main/bots/cognition/social-store'
import { cognitionContext } from '../../../../src/main/bots/cognition/store'
import { dbTest } from './cognition-db'
import type { Client } from 'pg'
import { botSettings, toolMind, type BotOperation, type BotTurnEntry } from '../../../../src/shared/bots'
import { ONEIRON_TOOLS } from '../../../../src/shared/capabilities'
import { expect, it } from 'vitest'
import { SettingsManager, type ContextEvent } from '@earendil-works/pi-coding-agent'
import { botContext, botSessionSettings } from '../../../../src/main/bots/context'

const user = (content: string) => ({ role: 'user' as const, content, timestamp: 1 })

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

async function round(mode: 'direct' | 'cognition', search: boolean,
  options: { compact?: boolean; fail?: boolean; people?: Client; offlineMind?: boolean; count?: number; interval?: number; budget?: number
    auto?: boolean; modelMemory?: boolean; request?: boolean | number[]; aborted?: boolean; change?: boolean; noEmbedding?: boolean
    perception?: string; customFormat?: string; thinking?: string; thinkingFormat?: string; mood?: boolean; contacts?: boolean
    afterUser?: ContextEvent['messages'] } = {}) {
  const home = await mkdtemp(join(tmpdir(), 'bot-turn-'))
  try {
    await mkdir(join(home, 'runtime'))
    const model = { provider: 'fixture', id: 'example' }
    const settings = botSettings(mode)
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
      if (op.action === 'profile') return bot
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return options.people ? cognitionContext(options.people, bot, op.query) :
        { social: [], strategy: [], character: [], revision: 0 }
      if (op.action === 'people' && options.people) return observe(options.people, { name: bot.name, userName: settings.userName }, settings.mind!, op)
      if (op.action === 'retain') return { meter: [], error: options.fail ? 'fixture failure' : undefined }
      if (op.action === 'recall') return [{ id: op.query === 'specific' ? 'extra' : 'match', content: '用户喜欢蓝色', revision: 1 }]
    }, join(home, 'sessions', 'bot.jsonl'), () => ({ model, getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx } } as any), () => ({ getModel: () => model } as any),
    async task => {
      stages[task.name] = JSON.parse(task.task)
      if (task.name === 'memory') reviews.push(stages.memory)
      if (task.name === 'understanding') perception = task.botStage
      if (task.name === 'decision') thinking = task.botStage
      if (task.name === 'understanding' && search) {
        const tool = runtime.tools.find(t => t.name === ONEIRON_TOOLS.memorySearch)!
        await tool.execute('search', { query: 'specific' }, undefined, undefined, {} as any)
      }
      if (options.people && task.name === 'decision') {
        const contacts = stages.decision.user.includes('介绍') ? {
          people: [{ id: 'visitor', name: '未央', expectation: '等待介绍' }],
          links: [{ from: 'self', to: 'visitor', label: '待介绍', status: 'proposed' },
            { from: 'user', to: 'visitor', label: '介绍人', status: 'reported' }]
        } : {}
        return { name: task.name, status: 'completed', text: JSON.stringify({ goal: '认识新朋友', contacts }) }
      }
      const text = task.name === 'memory' ? JSON.stringify(options.change
        ? [{ operation: 'remember', content: '喜欢蓝色', confidence: 95, weight: 80 }] : [])
        : task.name === 'understanding' ? options.perception ?? JSON.stringify({ memoryIds: ['match', 'extra'] })
        : options.thinking ?? JSON.stringify({ goal: '回应问候' })
      return { name: task.name, status: 'completed', text }
    }, home, [], () => true)
    await runtime.extension({ on: (key: string, fn: any) => { hooks[key] = fn },
      getActiveTools: () => [], setActiveTools: () => {} } as any)
    const branch: { id: string; type: string; message: unknown }[] = []
    const ctx = { abort: () => {}, sessionManager: { getBranch: () => branch, getSessionId: () => 'sid',
      getLeafId: () => branch.at(-1)?.id ?? null }, ui: { notify: () => {} } }
    const request = runtime.tools.find(t => t.name === ONEIRON_TOOLS.memoryRequest)
    const requestHidden = request?.prepareLoadout?.({} as any)?.hiddenDeclarations?.includes(ONEIRON_TOOLS.memoryRequest) ?? false
    let projected
    for (let i = 1; i <= (options.count ?? 1); i++) {
      const prompt = options.people ? (i === 1 ? '呱呱！我要给你介绍一个新朋友哦，他的名字叫未央，怎么样' : '还记得未央吗？') : 'hello'
      const priorCalls = calls.length
      actionPrompt = (await hooks.before_agent_start!({ messageType: 'user', prompt }, ctx)).systemPrompt
      // Preflight drains the previous turn's background extraction before reading this turn's profile.
      const profile = calls.findLastIndex(op => op.action === 'profile')
      expect(profile).toBeGreaterThanOrEqual(priorCalls)
      expect(calls.slice(profile).some(op => op.action === 'recall' || op.action === 'activity')).toBe(false)
      await hooks.agent_start!({}, ctx)
      projected = hooks.context!({ messages: [...branch.map(entry => entry.message), user(prompt), ...options.afterUser ?? []] })
      if (options.request === true || (Array.isArray(options.request) && options.request.includes(i))) {
        await request!.execute('request', { task: '记下偏好' }, undefined, undefined, {} as any)
      }
      branch.push({ type: 'message', id: 'u' + i, message: user(options.people ? prompt : '我喜欢蓝色') },
        { type: 'message', id: 'a' + i, message: { role: 'assistant', content: [], stopReason: 'stop', usage: emptyUsage() } })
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
    return { calls, stages, projected, result, repeated, reviews, perception, thinking, action, actionPrompt, requestHidden }
  } finally { await rm(home, { recursive: true, force: true }) }
}

dbTest('remembers an introduction without claiming contact or requiring an embedding call', async db => {
  const options = { people: db, noEmbedding: true }
  const { calls, stages } = await round('cognition', false, { ...options, count: 2 })
  expect(calls.filter(op => op.action === 'people')[0]).toMatchObject({ source: { turn: 'u1' } })
  expect(stages.understanding).not.toHaveProperty('contacts')
  expect(stages.decision.contacts.people).toMatchObject([
    { name: '呱呱' }, { name: '长乐' }, { name: '未央', met: false, expectation: '等待介绍' }
  ])
  expect(stages.decision.contacts.links).toMatchObject([
    { from: 'self', to: 'p1', status: 'proposed' }, { from: 'user', to: 'p1', status: 'reported' }
  ])
  expect(calls.some(c => c.action === 'recall')).toBe(false)
  expect((await round('cognition', false, { ...options, aborted: true })).calls.some(c => c.action === 'people')).toBe(false)
})

it('keeps all three stages but skips memory and inactive personality input', async () => {
  const { calls, stages, projected } = await round('cognition', true, { offlineMind: true, interval: 1 })
  expect(stages.understanding).toBeDefined()
  expect(stages.decision).toBeDefined()
  expect(JSON.stringify([stages, projected])).not.toMatch(/休眠的设定|memorySearchResults|botState/)
  expect(calls.filter(c => ['recall', 'commit', 'learn', 'reflect'].includes(c.action))).toEqual([])
  expect(stages.memory).toBeUndefined()
})

it('passes selected perception facts once per stage and keeps the complete record for status', async () => {
  const perception = JSON.stringify({ time: ['昨天'], dialogue: ['用户提到颜色'], memoryIds: ['extra', 'unknown'], reply: '为您推荐蓝色' })
  const result = await round('cognition', true, { perception })
  const input = result.stages.understanding
  expect(Object.keys(input).sort()).toEqual(['currentTime', 'memorySearchResults', 'outputFormat', 'recentDialogue', 'user'])
  expect(result.perception).toMatchObject({ perception: true, memorySearch: true, systemPrompt: expect.stringContaining('禁止向用户回复') })
  const notes = '时间线索：昨天\n对话：用户提到颜色'
  expect(result.stages.decision).toMatchObject({ currentTime: input.currentTime, understanding: notes })
  for (const stage of [result.stages.decision, result.action]) {
    expect(stage.memorySearchResults).toMatchObject([{ id: 'extra' }])
    expect(JSON.stringify(stage).match(/用户喜欢蓝色/g)).toHaveLength(1)
    expect(stage).not.toHaveProperty('recentDialogue')
  }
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

it('hands the action agent a plan, actual dialogue and current mood without a draft answer or social updates', async () => {
  const contacts = { people: [{ id: 'user', name: '长乐' }] }
  const thinking = JSON.stringify({ intent: '查询', goal: '核对本地资料', constraints: ['只读'], steps: ['查看记录'], questions: ['日期范围'],
    reply: '已经检查完毕', contacts, botStateUpdate: { emotion: '好奇' } })
  const result = await round('cognition', false, { thinking, mood: true, contacts: true, count: 2,
    perception: JSON.stringify({ dialogue: ['提过颜色'], memoryIds: [] }) })
  expect(result.thinking).toMatchObject({ memorySearch: false, systemPrompt: expect.stringContaining('禁止代拟回复') })
  expect(result.stages.decision.outputFormat).toContain('contacts')
  expect(result.stages.decision.outputFormat).toContain('botStateUpdate')
  expect(result.stages.understanding.recentDialogue[0].text).toBe('我喜欢蓝色')
  expect(result.stages.decision).not.toHaveProperty('recentDialogue')
  expect(result.projected.messages[0]).toEqual(user('我喜欢蓝色'))
  const plan = '意图：查询\n目标：核对本地资料\n约束：只读\n待执行：查看记录\n待确认：日期范围'
  expect(result.action.decision).toBe(plan)
  expect(result.action.botState).toMatchObject({ emotion: '好奇', state: '良好' })
  expect(result.action).not.toHaveProperty('memorySearchResults')
  expect(JSON.stringify(result.action)).not.toMatch(/已经检查完毕|长乐|botStateUpdate|提过颜色/)
  expect(result.actionPrompt).toContain('实际工具回执')
  expect(result.calls).toContainEqual({ action: 'people', update: contacts, source: { turn: 'u2' } })
  expect(result.calls).toContainEqual(expect.objectContaining({ action: 'activity', run: expect.objectContaining({ role: 'decision', output: plan }) }))
})

it('keeps a failed worker result visible to action alongside the original request and plan', async () => {
  const toolName = ONEIRON_TOOLS.sessions
  const afterUser: ContextEvent['messages'] = [
    { role: 'assistant', api: 'openai-completions', provider: 'test', model: 'test', timestamp: 2, usage: emptyUsage(),
      stopReason: 'toolUse', content: [{ type: 'toolCall', id: 'call', name: toolName, arguments: { operation: 'result', session: 'w' } }] },
    { role: 'toolResult', toolCallId: 'call', toolName, isError: false, timestamp: 3,
      content: [{ type: 'text', text: JSON.stringify({ session: 'w', status: 'settled', state: 'failed', output: '读取失败' }) }] }
  ]
  const { projected, actionPrompt, action } = await round('cognition', false, { afterUser, thinking: '{"steps":["核对文件"]}' })
  expect(actionPrompt).toContain(`${toolName}（operation: result）`)
  expect(action.decision).toBe('待执行：核对文件')
  expect(projected.messages[0].content).toMatch(/hello$/)
  expect(projected.messages.slice(1)).toEqual(afterUser)
})

it('accepts explicitly empty stage fields without reporting a parse failure', async () => {
  const { calls } = await round('cognition', false, { perception: '{"dialogue":[]}', thinking: '{"steps":[]}' })
  for (const role of ['understanding', 'decision']) {
    expect(calls).toContainEqual({ action: 'activity', run: expect.objectContaining({ role, status: 'completed' }) })
  }
})

it('drops free-form draft replies from default thinking and preserves explicit custom formats', async () => {
  const plain = await round('cognition', false, { thinking: '我来帮你查好了！' })
  expect(plain.action.decision).toBe('')
  expect(plain.calls).toContainEqual({ action: 'activity', run: expect.objectContaining({
    role: 'decision', status: 'failed', error: expect.stringContaining('JSON')
  }) })
  expect(plain.projected.messages[0].content).toMatch(/hello$/)
  const custom = await round('cognition', false, { customFormat: '逐行摘录', perception: '用户：hello',
    thinkingFormat: '单行方案', thinking: '用英语问候' })
  expect(custom.stages.understanding.outputFormat).toBe('逐行摘录')
  for (const role of ['understanding', 'decision']) {
    expect(custom.calls).toContainEqual({ action: 'activity', run: expect.objectContaining({ role, status: 'completed' }) })
  }
  expect(custom.stages.decision).toMatchObject({ understanding: '用户：hello', outputFormat: '单行方案' })
  expect(custom.action).toMatchObject({ understanding: '用户：hello', decision: '用英语问候' })
})

it('recalls before perception and shares additional searches with thinking and action', async () => {
  const plain = await round('cognition', false)
  expect(plain.calls.filter(c => c.action === 'recall')).toEqual([{ action: 'recall', query: 'hello' }])
  const { calls, stages, projected } = await round('cognition', true)
  expect(calls.filter(c => c.action === 'recall')).toEqual([{ action: 'recall', query: 'hello' }, { action: 'recall', query: 'specific' }])
  expect(stages.understanding.memorySearchResults).toMatchObject([{ id: 'match' }])
  expect(stages.decision.memorySearchResults).toMatchObject([{ id: 'match' }, { id: 'extra' }])
  expect(projected.messages[0].content).toContain('extra')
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
  expect(disabled.projected.messages).toHaveLength(3)
  const done = await round('direct', false, { compact: true, interval: 1 })
  expect(done.calls.filter(op => op.action === 'retain')).toHaveLength(1)
  expect(done.result).toBe('没有待提炼的对话，近期窗口已重置。')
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
