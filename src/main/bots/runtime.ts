import { ONEIRON_TOOLS } from '../../shared/capabilities'
import { dirname, join } from 'node:path'
import { contentText, clampThinkingLevel, getSupportedThinkingLevels, type AssistantMessage, type ImageContent, type Usage } from '@earendil-works/pi-ai'
import { defineTool, SessionManager, type AgentSession, type ExtensionContext, type ExtensionFactory, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { botThinkingLevel, childTurnLimit, mindOf } from '../../shared/bots'
import type { Bot, BotChannel, BotModel, BotRun, BotTurnEntry, Fact, MemoryChange, PeopleUpdate, Stage } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import { emptyUsage, type createSubagentRunner, type SubagentResult } from '../agent/subagents'
import type { SubagentSettings } from '../../shared/subagents'
import { sessionMode } from '../agent/wire'
import { dailyDelay, localDay } from '../memory/maintenance'
import type { GroupTurn } from './groups'
import type { groupContext } from './groups/context'
import { runGroupTurn } from './groups/runtime'
import { groupActivity, type GroupCommand } from './groups/activity'
import { botContext, windowStart } from './context'
import { memoryBatch } from './memory-batch'
import { dialogueEntry } from './dialogue'
import { botStoragePaths } from './storage-layout'
import { AUTO_MEMORY_INSTRUCTIONS, BOT_COGNITION_MEMORY_RESPONSIBILITY, PERCEPTION_FORMAT, responsibilities, thinkingFormat } from './prompts'
import { botState, reviews, structured } from './reflection'
import { managedSessions } from './workers'
import { registerLocalModels } from './local-models'
import { wakeupGuidance, wakeupTool } from './wakeup-tool'
import { pluginDispatcher } from './plugins'

const coding = new Set(['read', 'grep', 'find', 'ls', 'write', 'edit', 'bash', 'powershell'])
function turnEntries(ctx: ExtensionContext, after?: string | null) {
  const branch = ctx.sessionManager.getBranch()
  return after ? branch.slice(branch.findIndex(e => e.id === after) + 1) : branch
}
function dialogue(entries: ReturnType<typeof turnEntries>) {
  return entries.flatMap(entry => {
    const turn = dialogueEntry(entry)
    return turn && entry.type === 'message' ? [{ ...turn, time: entry.message.timestamp }] : []
  })
}

function stageNotes(...fields: [string, unknown][]) {
  const lines: string[] = []
  for (const [label, value] of fields) {
    for (const item of Array.isArray(value) ? value : [value]) {
      if (typeof item === 'string' && item.trim()) lines.push(`${label}：${item.trim()}`)
    }
  }
  return lines.join('\n')
}

function perceptionNotes(text: string, time: Date, memories: Fact[], custom: boolean) {
  if (custom) return { output: text, notes: text, selected: memories }
  const data = structured<{ time: string[]; dialogue: string[]; memoryIds: string[] }>(text)
  const notes = stageNotes(['时间线索', data?.time], ['对话', data?.dialogue])
  const ids = new Set(Array.isArray(data?.memoryIds) ? data.memoryIds : [])
  const selected = memories.filter(fact => ids.has(fact.id))
  // Status shows the full record. Downstream stages receive the facts separately, with weights and IDs.
  const output = [`当前时间：${time.toISOString()}`, notes, ...selected.map(fact => `记忆 [${fact.id}]：${fact.content}`)]
    .filter(Boolean).join('\n')
  const formatError = [data?.time, data?.dialogue, data?.memoryIds].some(Array.isArray)
    ? undefined : '感知结果缺少可用的 JSON 字段，已跳过本阶段的提取内容。'
  return { output, notes, selected, formatError }
}

function thinkingNotes(text: string, custom: boolean) {
  const plan = structured<{ intent?: string; goal?: string; constraints?: string[]; steps?: string[]; questions?: string[]
    contacts?: PeopleUpdate; botStateUpdate?: { emotion?: string; state?: string } }>(text)
  const output = custom ? text : stageNotes(['意图', plan?.intent], ['目标', plan?.goal], ['约束', plan?.constraints],
    ['待执行', plan?.steps], ['待确认', plan?.questions])
  const hasPlan = typeof plan?.intent === 'string' || typeof plan?.goal === 'string'
    || [plan?.constraints, plan?.steps, plan?.questions].some(Array.isArray)
  const formatError = custom || hasPlan || plan?.contacts || plan?.botStateUpdate
    ? undefined : '思考结果缺少可用的 JSON 字段，已跳过本阶段的方案。'
  return { output, contacts: plan?.contacts, mood: plan?.botStateUpdate, formatError }
}

export function trackRun(call: BotChannel, details: Omit<BotRun, 'started' | 'status'>) {
  const run: BotRun = { ...details, started: Date.now(), status: 'running' }
  const publish = () => { void call({ action: 'activity', run: { ...run } }).catch(() => {}) }
  publish()
  return {
    progress(label: string) {
      run.tools = [...(run.tools ?? []), { at: Date.now(), label }]
      publish()
    },
    done(status: BotRun['status'], samples: Usage[] = [], error?: string, output?: string) {
      if (samples.length) {
        const usage = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }
        let tokens = 0
        for (const item of samples) {
          usage.input += item.input
          usage.output += item.output
          usage.cacheRead += item.cacheRead
          usage.cacheWrite += item.cacheWrite
          tokens += item.totalTokens
        }
        Object.assign(run, { tokens, usage })
      }
      Object.assign(run, { status, ended: Date.now(), error, output })
      publish()
    }
  }
}

export async function readBotProfile(call: BotChannel) {
  const bot = await call({ action: 'profile' }) as Bot
  return bot.settings.mode === 'cognition' && !mindOf(bot.settings).memory ? { ...bot, embedding: null } : bot
}

export async function createBotRuntime(call: BotChannel, sessionPath: string, session: () => AgentSession, models: () => ModelRuntime,
  runChild: ReturnType<typeof createSubagentRunner>, agentDir: string, extensions: string[], enabled: (name: string) => boolean, initial?: Bot) {
  const paths = botStoragePaths(dirname(dirname(sessionPath)))
  const file = (name: string) => join(paths.runtime, name + '.json')
  const profile = () => readBotProfile(call)
  let bot = initial ?? await profile()
  const cognitive = bot.settings.mode === 'cognition'
  const canReview = () => cognitive && bot.settings.reflection && bot.embedding &&
    reviews(mindOf(bot.settings), bot.settings.reflection === 'proactive')
  const state = botState(paths.runtime, call)
  const actionModel = () => bot.settings.models.action ?? bot.model
  const register = (runtime: ModelRuntime) => registerLocalModels(runtime, [bot.model, ...Object.values(bot.settings.models),
    bot.settings.memoryProfile.model, bot.settings.workerProfile.model])
  const select = (runtime: ModelRuntime, { provider, id }: BotModel) => {
    const model = runtime.getModel(provider, id)
    if (!model) throw new Error(`找不到模型 ${provider}/${id}`)
    return model
  }
  const plugins = pluginDispatcher(bot.cwd, agentDir, extensions, enabled)
  const preparePlugins = () => session().getActiveToolNames().includes(plugins.tool.name)
    ? plugins.prepare(bot.pluginIds) : Promise.resolve('')
  const start = (details: Omit<BotRun, 'started' | 'status'>) => trackRun(call, details)
  const workers = managedSessions(paths, call, () => bot, models, runChild, preparePlugins, start)
  const tasks: string[] = [], memories: Fact[] = []
  const recall = async (query: string) => {
    const found = await call({ action: 'recall', query }) as Fact[]
    for (const item of found) if (!memories.some(m => m.id === item.id)) memories.push(item)
    return found
  }
  const search = defineTool({ name: ONEIRON_TOOLS.memorySearch, label: '查找心智记忆',
    prepareLoadout: () => !mindOf(bot.settings).memory ? { hiddenDeclarations: [ONEIRON_TOOLS.memorySearch] } : {},
    description: '查找与问题相关的长期记忆，返回内容、权重、置信度和记忆 ID。',
    parameters: Type.Object({ query: Type.String() }), async execute(_id, { query }) {
      const items = bot.embedding ? await recall(query) : []
      return { content: [{ type: 'text' as const, text: JSON.stringify(items) }], details: {} }
    } })
  const modelMemory = () => bot.settings.modelMemory ?? (bot.settings.autoMemory === false)
  const memoryTool = defineTool({ name: ONEIRON_TOOLS.memoryRequest, label: '整理心智记忆',
    prepareLoadout: () => modelMemory() && bot.embedding ? {} : { hiddenDeclarations: [ONEIRON_TOOLS.memoryRequest] },
    description: 'Request an independent memory task after the current response. Describe the facts to remember, refine or forget.',
    parameters: Type.Object({ task: Type.String() }), async execute(_id, { task }) {
      if (!mindOf(bot.settings).memory) throw new Error('长期记忆已关闭')
      if (!modelMemory()) throw new Error('模型主动提炼已关闭')
      if (!bot.embedding) throw new Error('请先配置嵌入模型')
      tasks.push(task)
      return { content: [{ type: 'text' as const, text: '已登记本轮记忆任务。' }], details: {} }
    } })
  let compact: () => Promise<string>
  let group: GroupCommand
  let wake: (id: string) => Promise<string>
  let runReflection: (() => Promise<string>) | undefined
  const extension: ExtensionFactory = pi => {
    let timer: NodeJS.Timeout | undefined
    let daily: Promise<void> | undefined, lastDay: number | undefined
    let review: Promise<void> | undefined, background: Promise<void> | undefined
    let waking: Promise<string> | undefined
    let controller = new AbortController()
    let member: ReturnType<typeof groupActivity> | undefined
    const appendUsage = (record: Parameters<typeof pi.appendUsage>[0], coverage?: SubagentResult['costCoverage']) => {
      member?.record(record.usage, coverage)
      pi.appendUsage(record)
    }
    let input = ''
    let priorLeaf: string | null
    let foreground: AbortSignal | undefined
    let contacts: PeopleUpdate | undefined
    let source: { understanding: string; decision: string } | undefined
    let codingTools: string[] | undefined
    let actionDone: ReturnType<typeof start> | undefined
    let answeredBy: SubagentResult['answeredBy']
    let previousModel = actionModel(), previousLevel = botThinkingLevel(bot.settings, 'action')

    const stageLimits = (level: SubagentSettings['defaultThinkingLevel']): SubagentSettings => ({
      maxParallel: 1, timeoutMinutes: Number.MAX_SAFE_INTEGER,
      maxTurns: childTurnLimit(bot.settings.stageMaxTurns),
      maxResultChars: Number.MAX_SAFE_INTEGER, defaultThinkingLevel: level
    })
    const runStage = async <T extends { output: string; formatError?: string }>(role: Stage | 'memory', systemPrompt: string, payload: object,
      project: (text: string) => T, images?: ImageContent[]) => {
      const settings = bot.settings, memory = settings.memoryProfile
      const model = (role === 'memory' ? memory.model : settings.models[role]) ?? bot.model
      const selected = select(models(), model)
      const requested = botThinkingLevel(settings, role)
      const level = requested ? clampThinkingLevel(selected, requested) : getSupportedThinkingLevels(selected)[0]
      // Stages use the session signal and their own turn cap, independent of subagent batches.
      const limits = stageLimits(level)
      const { done, progress } = start({ role, model, thinkingLevel: level, reflection: !foreground && role !== 'memory' })
      const perception = role === 'understanding' && !!foreground
      const memorySearch = !!bot.embedding && (perception || role === 'memory')
      const result = await runChild({ name: role, model, task: JSON.stringify(payload),
        botStage: { systemPrompt, memorySearch, perception, images } },
        foreground ?? controller.signal, progress, limits, member?.observer(role)).catch(error => {
          done('failed', undefined, String(error))
          throw error
        })
      const projected = result.status === 'completed' ? project(result.text) : undefined
      // A projection failure belongs to this stage. Retain usage and continue the original turn.
      const error = result.status === 'failed' ? result.text : projected?.formatError
      done(projected?.formatError ? 'failed' : result.status, result.usage ? [result.usage] : [], error, projected?.output)
      if (role === 'action') answeredBy = result.answeredBy
      if (result.usage) appendUsage({ kind: `bot_${role}`, provider: result.answeredBy?.provider ?? model.provider,
        model: result.answeredBy?.model ?? model.id, usage: result.usage }, result.costCoverage)
      if (!projected) throw new Error(result.text)
      return projected
    }
    const stage = async (role: Stage | 'memory', prompt: string, payload: object) =>
      (await runStage(role, prompt, payload, output => ({ output }))).output
    const report = (ctx: ExtensionContext, e: unknown) => {
      const text = e instanceof Error ? e.message : String(e)
      ctx.ui.notify(text, 'error')
      return writeAtomicJson(file('last-error'), { text, time: Date.now() })
    }
    async function collect(entries?: BotTurnEntry[]) {
      const { done } = start({ role: entries ? 'retain' : 'daily', model: bot.settings.memoryProfile.model })
      const result = await call(entries ? { action: 'retain', entries } : { action: 'daily' }).catch(error => {
        done('failed', undefined, String(error))
        throw error
      }) as {
        meter: { provider: string; model: string; usage: Usage; kind?: string }[]; error?: string }
      done(result.error ? 'failed' : 'completed', result.meter.map(item => item.usage), result.error)
      for (const usage of result.meter) appendUsage({ kind: entries ? 'bot_retain' : 'bot_daily', ...usage })
      if (result.error) throw new Error(result.error)
    }
    const batch = memoryBatch(file('memory-batch'))
    const automatic = () => bot.embedding && (cognitive ? bot.settings.autoMemory !== false : bot.settings.memoryProfile.model)
    async function refine(turn: BotTurnEntry[], requested: boolean) {
      const instructions = [BOT_COGNITION_MEMORY_RESPONSIBILITY, (!requested || automatic()) && AUTO_MEMORY_INSTRUCTIONS,
        requested && '处理 tasks 中的记忆请求。source、memories 和 work 属于最后一轮，与这批对话中的相同事实合并处理。',
        mindOf(bot.settings).preference && '可记录用户明确表达的长期偏好。'].filter(Boolean).join('\n')
      const evidence = requested ? { tasks, turn, source, memories, work: member ? undefined : workers.results } : { turn }
      const raw = await stage('memory', instructions, { ...evidence,
        outputFormat: 'JSON 数组，每项为 {operation: remember | update | forget, id: 已有记忆ID, content: 正文, weight: 0到100整数（forget 时降低权重）, confidence: 0到100整数}。' })
      const changes = structured<MemoryChange[]>(raw)
      if (!Array.isArray(changes)) throw new Error('记忆代理未给出可用的修改列表')
      if (changes.length) await call({ action: 'commit', changes })
    }
    const extract = (entries: BotTurnEntry[], requested: boolean) => cognitive ? refine(entries, requested) : collect(entries)
    function scheduleDaily(ctx: ExtensionContext) {
      clearTimeout(timer)
      const delay = dailyDelay(bot, lastDay)
      if (delay === undefined || !ctx.sessionManager.getBranch().some(e => e.type === 'message' && e.message.role === 'user')) return
      timer = setTimeout(() => {
        if (waking) { void waking.then(() => { if (!controller.signal.aborted) scheduleDaily(ctx) }, () => {}); return }
        if (!ctx.isIdle() || controller.signal.aborted) return
        lastDay = localDay()
        daily = collect().catch(error => report(ctx, error)).finally(() => { daily = undefined })
        scheduleDaily(ctx)
      }, delay)
      timer.unref()
    }
    if (!cognitive) pi.on('session_start', (_, ctx) => scheduleDaily(ctx))

    function publish(text: string, author: NonNullable<SubagentResult['answeredBy']>, source: string) {
      const action = session()
      const message: AssistantMessage = { role: 'assistant', ...author, timestamp: Date.now(),
        content: [{ type: 'text', text }], stopReason: 'stop', usage: emptyUsage() }
      const entryId = action.sessionManager.appendMessage(message)
      action.agent.state.messages = [...action.agent.state.messages, message]
      pi.appendEntry(source, { entryId })
    }

    function stagePrompts() {
      const custom = bot.settings.customStages
      const get = (role: Stage) => {
        const stage = custom.enabled ? custom.stages[role] : undefined
        return stage?.prompt.trim() || stage?.outputSchema?.trim() ? stage : undefined
      }
      const mind = mindOf(bot.settings)
      const prompt = (role: Stage) => {
        const extra = get(role)?.prompt.trim()
        const base = responsibilities(role, mind, !!bot.embedding && modelMemory())
        return role === 'understanding' && extra ? `${extra}\n${base}` : extra || base
      }
      return { get, mind, prompt }
    }

    async function think(user: string, recentDialogue: unknown[], images?: ImageContent[], room?: Awaited<ReturnType<typeof groupContext>>['room']) {
      const { get, mind, prompt } = stagePrompts()
      const { social, character, strategy, contacts: directory } = await state.context(room ? [user, ...room.roster.map(m => m.name)].join('\n') : user)
      const observed = { currentTime: new Date(), recentDialogue, user, room,
        ...(bot.embedding && { memorySearchResults: memories }) }
      const format = get('understanding')?.outputSchema?.trim()
      const perception = await runStage('understanding', prompt('understanding'), { ...observed, outputFormat: format || PERCEPTION_FORMAT },
        text => perceptionNotes(text, observed.currentTime, memories, !!format), images)
      const shared = {
        name: bot.name, instructions: bot.instructions, rules: bot.rule, codingProjects: bot.projects,
        contacts: directory, persona: mind.personality ? bot.settings.persona : undefined,
        ...(character.length && { character }), ...(perception.selected.length && { memorySearchResults: perception.selected })
      }
      const thinking = get('decision')
      const schema = thinking?.outputSchema?.trim()
      let botState = mind.mood ? await state.emotion() : undefined
      const plan = await runStage('decision', prompt('decision'), {
        ...shared, botState, user, room, currentTime: observed.currentTime, understanding: perception.notes,
        recentDialogue: thinking || room ? observed.recentDialogue : undefined,
        ...(social.length && { social }), ...(strategy.length && { strategy }), outputFormat: schema || thinkingFormat(mind) +
          (room && mind.people ? '群聊中也以成员的实际发言为依据，按 roster 的 bot: 编号和名字记录成员印象、合作与关系变化，角色职责仅在本群有效。' : '')
      }, text => thinkingNotes(text, !!schema))
      if (mind.people) contacts = plan.contacts
      if (mind.mood && plan.mood) botState = await state.saveMood(plan.mood)
      source = { understanding: perception.notes, decision: plan.output }
      await writeAtomicJson(file('cognition'), { understanding: perception.output, decision: plan.output,
        time: Date.now(), recalled: memories.map(({ id, revision }) => ({ id, revision })) })
      const action = get('action')
      return { ...shared, botState, decision: plan.output, currentTime: new Date(),
        understanding: format || action ? perception.notes : undefined, outputFormat: action?.outputSchema }
    }

    // Wakeups and group replies both use the active member's tools and model
    // in an in-memory conversation, with a single usage and activity receipt.
    async function memberAction(name: 'group' | 'wakeup', label: string, workerPlugins: string, workerPrompt: string,
      payload: object, signal: AbortSignal, project: (raw: string) => string, images?: ImageContent[]) {
      const model = actionModel(), level = botThinkingLevel(bot.settings, 'action')
      const { done, progress } = start({ role: name === 'group' ? 'action' : 'wakeup', task: label, model, thinkingLevel: level })
      const reply = await runChild({ name, model, ...(name === 'group' ? { botGroup: { images } } : { botWakeup: true }),
        workerSession: SessionManager.inMemory(bot.cwd), workerPlugins, workerPrompt, task: JSON.stringify(payload)
      }, signal, progress, stageLimits(level), member?.observer('action')).catch(error => { done('failed', [], String(error)); throw error })
      if (reply.usage) appendUsage({ kind: 'bot_' + name, provider: model.provider, model: model.id, usage: reply.usage }, reply.costCoverage)
      const text = project(reply.text)
      done(reply.status, reply.usage ? [reply.usage] : [], reply.status === 'completed' ? undefined : reply.text, text)
      return { reply, text }
    }

    group = async (argument, stop, progress) => {
      if (stop) {
        if (argument === member?.id) controller.abort()
        return ''
      }
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx || !ctx.isIdle() || foreground || waking || review || background || daily) return 'busy'
      const turn = JSON.parse(argument) as GroupTurn
      controller = new AbortController()
      const active = controller, { signal } = active
      const activity = groupActivity(turn, signal, progress)
      member = activity
      progress?.({ stage: 'starting' })
      const run = async () => {
        bot = await profile()
        if (bot.botId !== turn.member.botId) throw new Error('群成员已变更')
        await register(models())
        applyCodingTools(ctx)
        const plugins = await preparePlugins()
        foreground = signal
        memories.length = tasks.length = 0
        source = contacts = undefined
        return runGroupTurn(turn, bot, signal, {
          call,
          async prepare({ user, recent, room, images }) {
            if (bot.embedding && user.text) await recall(user.text)
            if (!cognitive) return { details: { projects: bot.projects, memories } }
            // Group actions already receive these in the system prompt. Keep
            // codingProjects from the cognitive plan as the only project list.
            const { instructions, rules, ...details } = await think(user.text, recent, images, room)
            return { details, contacts, prompt: stagePrompts().get('action')?.prompt }
          },
          async respond(label, instruction, payload, project, images) {
            const prompt = [bot.instructions, bot.rule, bot.soul, instruction].filter(Boolean).join('\n')
            const { reply, text } = await memberAction('group', label, plugins, prompt, payload, signal, project, images)
            if (reply.status !== 'completed') throw new Error(reply.text)
            return text
          },
          async remember(entries) {
            if (!automatic() && !tasks.length) return
            if (!cognitive) activity.retaining()
            await extract(entries, tasks.length > 0)
          }
        })
      }
      waking = run().then(
        result => JSON.stringify({ ...result, usage: activity.usage }),
        error => JSON.stringify({ text: '', error: error instanceof Error ? error.message : String(error), usage: activity.usage })
      )
      try { return await waking } finally {
        member = undefined
        foreground = undefined
        memories.length = tasks.length = 0
        waking = undefined
        if (controller === active) controller = new AbortController()
      }
    }

    wake = async id => {
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx || !ctx.isIdle() || foreground || waking || review || background || daily) return 'busy'
      const active = controller
      const run = async () => {
        const current = await profile()
        if (!current.wakeup?.enabled) return 'disabled'
        if (!ctx.isIdle() || active !== controller || active.signal.aborted || daily) return 'busy'
        const plan = await call({ action: 'wake.claim', id }) as { intent: string; speak: boolean } | null
        if (!plan) return 'retired'
        bot = current
        await register(models())
        applyCodingTools(ctx)
        const workerPlugins = await preparePlugins()
        const branch = ctx.sessionManager.getBranch()
        const recent = windowStart(branch, entry => entry.type === 'message' ? entry.message : undefined, bot.settings)
        const prompt = [bot.instructions, bot.rule, bot.soul, mindOf(bot.settings).personality && bot.settings.persona,
          '这是定时唤醒。按计划意图核对现状并执行授权范围内的后续工作。近期对话仅作上下文。',
          pi.getActiveTools().includes(ONEIRON_TOOLS.wakeup) && wakeupGuidance,
          plan.speak ? '仅在有必要告知用户时返回 JSON {"message":"给用户的消息"}，否则返回 {}。' : '静默执行，完成后返回 {}。'].filter(Boolean).join('\\n')
        const { reply, text } = await memberAction('wakeup', plan.intent, workerPlugins, prompt, {
          intent: plan.intent, now: new Date(), projects: bot.projects, recentDialogue: dialogue(branch.slice(recent))
        }, active.signal, raw => {
          const message = structured<{ message?: string }>(raw)?.message
          return plan.speak && typeof message === 'string' ? message.trim() : ''
        })
        if (reply.status === 'completed' && text && reply.answeredBy && !active.signal.aborted) {
          const latest = await profile()
          if (latest.wakeup?.enabled && latest.wakeup.speak) publish(text, reply.answeredBy, 'oneiron-bot-wakeup')
        }
        return reply.status
      }
      waking = run().catch(async error => { await report(ctx, error); return 'failed' })
      try { return await waking } finally { waking = undefined }
    }

    function applyCodingTools(ctx: ExtensionContext) {
      const enabled = pi.getActiveTools()
      const planning = sessionMode(ctx.sessionManager.getBranch()) === 'plan'
      const active = enabled.filter(name => coding.has(name))
      if (!planning) codingTools ??= active
      const available = planning ? active : codingTools ?? active
      pi.setActiveTools([...enabled.filter(name => !coding.has(name)), ...available.filter(name => bot.tools.includes(name))])
    }

    async function reflectNow(): Promise<string> {
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx) throw new Error('智能体会话不可用')
      const active = controller
      try {
        const current = await profile()
        if (waking || foreground || active !== controller) return '当前会话不空闲，跳过本次反思'
        bot = current
        if (!canReview()) return '当前未开启空闲反思或缺少嵌入模型'
        if (!ctx.isIdle() || review || background || daily) return '当前会话不空闲，跳过本次反思'
        await register(models())
        if (waking || foreground || active !== controller) return '当前会话不空闲，跳过本次反思'
        const work = state.review(stage, bot.settings.reflection === 'proactive', text => {
          // The private action already reported its usage. Publish only its final
          // words in the permanent SDK branch, then notify the mounted reader.
          publish(text, answeredBy!, 'oneiron-bot-reflection')
        }, () => ctx.isIdle() && !active.signal.aborted, mindOf(bot.settings), bot.settings.persona)
        const outcome = work.then(() => '反思完成')
        const tracked = work.then(() => {}, () => {})
        review = tracked
        void tracked.finally(() => { if (review === tracked) review = undefined })
        return await outcome
      } catch (error) {
        if (!active.signal.aborted) { await report(ctx, error); throw error }
        return '反思已中止'
      }
    }
    workers.setUsageSink(usage => pi.appendUsage({ kind: 'bot_worker', ...usage }))
    let contextTurns = bot.settings.contextTurns
    async function settle() {
      clearTimeout(timer)
      if ((review || waking) && !background) controller.abort()
      if (daily) await call({ action: 'pauseDaily' })
      await Promise.all([review, background, daily, waking])
      controller = new AbortController()
    }
    compact = async () => {
      const ctx = session().extensionRunner!.createCommandContext()
      await settle()
      try {
        bot = await profile()
        if (cognitive && !mindOf(bot.settings).memory) return '请先开启长期记忆。'
        if (!bot.embedding) return '请先配置嵌入模型。'
        if (!cognitive && !bot.settings.memoryProfile.model) return '请先配置记忆提炼模型。'
        await register(models())
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        const from = await batch.start(sid, branch)
        if (!branch.slice(from).some(e => e.type === 'message' && e.message.role === 'user')) return '近期窗口已为空。'
        const extracted = await batch(sid, branch, from, bot.settings.contextTurns, extract, undefined, 'manual')
        contextTurns = 0
        memories.length = tasks.length = 0
        return extracted ? '记忆提炼完成，近期窗口已重置。' : '没有待提炼的对话，近期窗口已重置。'
      } catch (error) {
        await report(ctx, error)
        return '记忆整理失败，近期窗口已保留。'
      } finally {
        if (!cognitive) scheduleDaily(ctx)
      }
    }
    // Augment only the SDK's per-request projection. The user's stored message
    // and the next turn's context stay free of prior rules and recalled facts.
    pi.on('session_before_compact', () => ({ cancel: true }))
    pi.on('context', event => {
      const messages = botContext(event.messages, { ...bot.settings, contextTurns })
      const index = messages.findLastIndex(m => m.role === 'user')
      const user = messages[index]
      if (input && user?.role === 'user') {
        messages[index] = { ...user, content: typeof user.content === 'string' ? `${input}\n\n${user.content}`
          : [{ type: 'text', text: input }, ...user.content] }
      }
      return { messages }
    })
    // SDK acknowledges the prepared prompt before awaiting agent_start.
    // Keep model/tool selection in preflight and run inference only after acceptance.
    let prepareTurn: (() => Promise<void>) | undefined
    pi.on('agent_start', async (_, ctx) => {
      const prepare = prepareTurn
      prepareTurn = undefined
      if (!prepare) return
      foreground = ctx.signal ? AbortSignal.any([ctx.signal, controller.signal]) : controller.signal
      try {
        foreground.throwIfAborted()
        await prepare()
      } catch (error) { ctx.abort(); await report(ctx, error); throw error }
    })
    pi.on('before_agent_start', async (event, ctx) => {
      prepareTurn = undefined
      if (event.messageType !== 'user') return
      await settle()
      input = ''
      tasks.length = memories.length = 0
      source = undefined
      contacts = undefined
      priorLeaf = ctx.sessionManager.getLeafId()
      foreground = ctx.signal ? AbortSignal.any([ctx.signal, controller.signal]) : controller.signal
      try {
        bot = await profile()
        if (cognitive) await workers.beginTurn()
        await preparePlugins()
        await register(models())
        const model = actionModel(), level = botThinkingLevel(bot.settings, 'action')
        const changed = previousModel.provider !== model.provider || previousModel.id !== model.id
        if (changed && !await pi.setModel(select(models(), model))) throw new Error('智能体模型切换失败')
        if (level !== previousLevel || (changed && (cognitive || level))) {
          const settings = session().settingsManager
          pi.setThinkingLevel(level ?? (cognitive ? getSupportedThinkingLevels(select(models(), model))[0]
            : settings.getModelThinkingLevel(model.provider, model.id) ?? settings.getDefaultThinkingLevel() ?? 'medium'))
        }
        previousModel = model
        previousLevel = level
        applyCodingTools(ctx)
        const branch = ctx.sessionManager.getBranch()
        const { prompt } = stagePrompts()
        prepareTurn = async () => {
          const from = await batch.start(ctx.sessionManager.getSessionId(), branch)
          const firstRecent = Math.max(from, windowStart(branch, entry => entry.type === 'message' ? entry.message : undefined, bot.settings, {
            role: 'user', content: [{ type: 'text', text: event.prompt }, ...event.images ?? []], timestamp: Date.now()
          }))
          contextTurns = from ? 1 + branch.slice(firstRecent).filter(e => e.type === 'message' && e.message.role === 'user').length
            : bot.settings.contextTurns
          if (automatic()) {
            await batch(ctx.sessionManager.getSessionId(), branch, firstRecent, bot.settings.contextTurns, extract)
              .catch(error => report(ctx, error))
            // Memory-agent lookups belong to the evicted batch, not the new prompt.
            memories.length = 0
          }
          if (bot.embedding && event.prompt) await recall(event.prompt)
          const beginAction = () => {
            const actual = session().model ?? model
            actionDone = start({ role: 'action', model: { provider: actual.provider, id: actual.id }, thinkingLevel: session().thinkingLevel })
          }
          if (!cognitive) {
            beginAction()
            input = JSON.stringify({ rules: bot.rule, soul: bot.soul, projects: bot.projects, memories })
            return
          }
          input = JSON.stringify(await think(event.prompt, dialogue(branch.slice(firstRecent)), event.images))
          beginAction()
        }
        const wakeHint = bot.wakeup?.enabled && pi.getActiveTools().includes(ONEIRON_TOOLS.wakeup)
          ? '\n' + wakeupGuidance
          : ''
        if (!cognitive) return { systemPrompt: `${event.systemPrompt}\n${bot.instructions}\n个人工具箱：${join(paths.files, 'tools')}${wakeHint}` }
        return { systemPrompt: (automatic() && !modelMemory()
          ? prompt('action') + '\n记忆代理按近期对话窗口批量提炼，无需申请。'
          : prompt('action')) + wakeHint }
      } catch (error) { ctx.abort(); await report(ctx, error); throw error }
    })
    pi.on('tool_execution_start', event => { actionDone?.progress(`正在调用 ${event.toolName}`) })
    pi.on('agent_settled', async (event, ctx) => {
      await workers.close()
      const replies = actionDone ? turnEntries(ctx, priorLeaf).flatMap(e =>
        e.type === 'message' && e.message.role === 'assistant' ? [e.message] : []) : []
      const answer = replies.at(-1)
      if (actionDone) {
        actionDone.done(event.aborted || answer?.stopReason === 'aborted' ? 'aborted' : answer?.stopReason === 'stop' ? 'completed' : 'failed',
          replies.map(m => m.usage), answer?.errorMessage ?? (answer?.stopReason === 'length' ? '达到输出长度上限' : undefined),
          answer && contentText(answer.content))
        actionDone = undefined
      }
      const completed = !!input && !event.aborted && (bot.embedding || (cognitive && mindOf(bot.settings).people))
      foreground = undefined
      input = ''
      if (!cognitive) scheduleDaily(ctx)
      if (!completed || answer?.stopReason !== 'stop') return
      const history = dialogue(turnEntries(ctx, priorLeaf)), user = history.findIndex(m => m.role === 'user')
      if (user < 0) return
      const turn = history.slice(user)
      const finish = async () => {
        if (cognitive && mindOf(bot.settings).people) {
          await call({ action: 'people', update: contacts ?? {}, source: { turn: turn[0]!.id } }).catch(error => report(ctx, error))
        }
        if (!bot.embedding) return
        const branch = ctx.sessionManager.getBranch()
        const firstRecent = windowStart(branch, entry => entry.type === 'message' ? entry.message : undefined, bot.settings)
        const sid = ctx.sessionManager.getSessionId()
        const requested = cognitive && tasks.length > 0
        if (automatic()) {
          if (await batch(sid, branch, firstRecent, bot.settings.contextTurns, extract, turn, requested ? 'request' : 'auto')) return
        } else {
          if (requested) {
            try { await refine(turn, true) }
            catch (error) {
              await batch(sid, branch, firstRecent, bot.settings.contextTurns, extract, turn, 'defer')
              throw error
            }
          } else await batch(sid, branch, firstRecent, bot.settings.contextTurns, extract, turn, 'defer')
        }
        // SOUL has its own UTC schedule, independent of the dialogue batch.
        if (!cognitive && bot.autoSoul) await collect([])
      }
      background = finish().catch(error => report(ctx, error)).finally(() => { background = undefined })
    })
    pi.on('session_shutdown', async () => {
      clearTimeout(timer)
      controller.abort()
      if (daily) await call({ action: 'pauseDaily' })
      await Promise.all([workers.close(), review, background, daily, waking])
    })
    runReflection = reflectNow
  }
  return { extension, group: (...args: Parameters<GroupCommand>) => group(...args), wake: (id: string) => wake(id), compact: () => compact(), reflect: () => runReflection
    ? runReflection() : Promise.reject(new Error('智能体会话尚未就绪')), tools: [wakeupTool(call, () => !!bot.wakeup?.enabled), plugins.tool, ...(cognitive ? [search, memoryTool, workers.tool] : [])],
    async selection(runtime: ModelRuntime) {
      await register(runtime)
      const model = select(runtime, actionModel())
      const level = botThinkingLevel(bot.settings, 'action')
      return { model, thinkingLevel: level ? clampThinkingLevel(model, level) : cognitive ? getSupportedThinkingLevels(model)[0] : undefined }
    }
  }
}
