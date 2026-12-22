import { ONEIRON_TOOLS } from '../../shared/capabilities'
import { dirname, join } from 'node:path'
import { contentText, clampThinkingLevel, getSupportedThinkingLevels, type AssistantMessage, type ImageContent, type Usage } from '@earendil-works/pi-ai'
import { defineTool, type AgentSession, type ExtensionContext, type ExtensionFactory, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { peopleFormat } from './cognition/people'
import { botThinkingLevel, childTurnLimit, mindOf } from '../../shared/bots'
import type { Bot, BotChannel, BotModel, BotRun, BotTurnEntry, Fact, MemoryChange, PeopleUpdate, Stage } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import { emptyUsage, type createSubagentRunner, type SubagentResult } from '../agent/subagents'
import type { SubagentSettings } from '../../shared/subagents'
import { sessionMode } from '../agent/wire'
import { dailyDelay, localDay } from '../memory/maintenance'
import { botContext, windowStart } from './context'
import { memoryBatch } from './memory-batch'
import { dialogueEntry } from './dialogue'
import { botStoragePaths } from './storage-layout'
import { AUTO_MEMORY_INSTRUCTIONS, BOT_COGNITION_MEMORY_RESPONSIBILITY, responsibilities } from './prompts'
import { botState, reviews, structured } from './reflection'
import { managedSessions } from './workers'
import { registerLocalModels } from './local-models'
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
  const memoryTool = defineTool({ name: ONEIRON_TOOLS.memoryRequest, label: '整理心智记忆',
    prepareLoadout: () => bot.settings.autoMemory || !mindOf(bot.settings).memory ? { hiddenDeclarations: [ONEIRON_TOOLS.memoryRequest] } : {},
    description: 'Request an independent memory task after the current response. Describe the facts to remember, refine or forget.',
    parameters: Type.Object({ task: Type.String() }), async execute(_id, { task }) {
      if (!mindOf(bot.settings).memory) throw new Error('长期记忆已关闭')
      if (!bot.embedding) throw new Error('请先配置嵌入模型')
      tasks.push(task)
      return { content: [{ type: 'text' as const, text: '已登记本轮记忆任务。' }], details: {} }
    } })
  let compact: () => Promise<string>
  let runReflection: (() => Promise<string>) | undefined
  const extension: ExtensionFactory = pi => {
    let timer: NodeJS.Timeout | undefined
    let daily: Promise<void> | undefined, lastDay: number | undefined
    let review: Promise<void> | undefined, background: Promise<void> | undefined
    let controller = new AbortController()
    let input = ''
    let priorLeaf: string | null
    let foreground: AbortSignal | undefined
    let contacts: PeopleUpdate | undefined
    let source: { understanding: string; decision: string } | undefined
    let codingTools: string[] | undefined
    let actionDone: ReturnType<typeof start> | undefined
    let answeredBy: SubagentResult['answeredBy']
    let previousModel = actionModel(), previousLevel = botThinkingLevel(bot.settings, 'action')

    // Each private stage has its own in-memory SDK session. Only the ordinary
    // understanding stage gets the parent's read tools; action keeps its SID.
    const stage = async (role: Stage | 'memory', systemPrompt: string, payload: object, read = false, images?: ImageContent[]) => {
      const settings = bot.settings, memory = settings.memoryProfile
      const model = (role === 'memory' ? memory.model : settings.models[role]) ?? bot.model
      const selected = select(models(), model)
      const requested = botThinkingLevel(settings, role)
      const level = requested ? clampThinkingLevel(selected, requested) : getSupportedThinkingLevels(selected)[0]
      // Stages have their own turn cap and are bounded by the session signal,
      // not the subagent batch limits. Their text feeds the next stage whole.
      const limits: SubagentSettings = {
        maxParallel: 1, timeoutMinutes: Number.MAX_SAFE_INTEGER,
        maxTurns: childTurnLimit(bot.settings.stageMaxTurns),
        maxResultChars: Number.MAX_SAFE_INTEGER, defaultThinkingLevel: level
      }
      const { done, progress } = start({ role, model, thinkingLevel: level, reflection: !foreground && role !== 'memory' })
      const result = await runChild({ name: role, model, task: JSON.stringify(payload), botStage: { systemPrompt, read, memory: role === 'memory', images } },
        foreground ?? controller.signal, progress, limits).catch(error => {
          done('failed', undefined, String(error))
          throw error
        })
      done(result.status, result.usage ? [result.usage] : [], result.status === 'failed' ? result.text : undefined,
        result.status === 'completed' ? result.text : undefined)
      if (role === 'action') answeredBy = result.answeredBy
      if (result.usage) pi.appendUsage({ kind: `bot_${role}`, provider: result.answeredBy?.provider ?? model.provider,
        model: result.answeredBy?.model ?? model.id, usage: result.usage })
      if (result.status !== 'completed') throw new Error(result.text)
      return result.text
    }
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
      for (const usage of result.meter) pi.appendUsage({ kind: entries ? 'bot_retain' : 'bot_daily', ...usage })
      if (result.error) throw new Error(result.error)
    }
    const batch = memoryBatch(file('memory-batch'))
    const automatic = () => bot.embedding && (cognitive ? bot.settings.autoMemory : bot.settings.memoryProfile.model)
    async function refine(turn: BotTurnEntry[], auto: boolean) {
      const instructions = [BOT_COGNITION_MEMORY_RESPONSIBILITY, auto && AUTO_MEMORY_INSTRUCTIONS,
        mindOf(bot.settings).preference && '可记录用户明确表达的长期偏好。'].filter(Boolean).join('\n')
      const evidence = auto ? { turn } : { tasks, turn, source, memories, work: workers.results }
      const raw = await stage('memory', instructions, { ...evidence,
        outputFormat: 'JSON 数组，每项为 {operation: remember | update | forget, id: 已有记忆ID, content: 正文, weight: 0到100整数（forget 时降低权重）, confidence: 0到100整数}。' })
      const changes = structured<MemoryChange[]>(raw)
      if (!Array.isArray(changes)) throw new Error('记忆代理未给出可用的修改列表')
      if (changes.length) await call({ action: 'commit', changes })
    }
    const extract = (entries: BotTurnEntry[]) => cognitive ? refine(entries, true) : collect(entries)
    function scheduleDaily(ctx: ExtensionContext) {
      clearTimeout(timer)
      const delay = dailyDelay(bot, lastDay)
      if (delay === undefined || !ctx.sessionManager.getBranch().some(e => e.type === 'message' && e.message.role === 'user')) return
      timer = setTimeout(() => {
        if (!ctx.isIdle() || controller.signal.aborted) return
        lastDay = localDay()
        daily = collect().catch(error => report(ctx, error)).finally(() => { daily = undefined })
        scheduleDaily(ctx)
      }, delay)
      timer.unref()
    }
    if (!cognitive) pi.on('session_start', (_, ctx) => scheduleDaily(ctx))

    async function reflectNow(): Promise<string> {
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx) throw new Error('智能体会话不可用')
      const active = controller
      try {
        bot = await profile()
        if (!canReview()) return '当前未开启空闲反思或缺少嵌入模型'
        if (!ctx.isIdle() || review || background || daily) return '当前会话不空闲，跳过本次反思'
        await register(models())
        const work = state.review(stage, bot.settings.reflection === 'proactive', text => {
          // The private action already reported its usage. Publish only its final
          // words in the permanent SDK branch, then notify the mounted reader.
          const action = session()
          const message: AssistantMessage = { role: 'assistant', ...answeredBy!, timestamp: Date.now(),
            content: [{ type: 'text', text }], stopReason: 'stop', usage: emptyUsage() }
          const entryId = action.sessionManager.appendMessage(message)
          action.agent.state.messages = [...action.agent.state.messages, message]
          pi.appendEntry('oneiron-bot-reflection', { entryId })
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
      if (review && !background) controller.abort()
      if (daily) await call({ action: 'pauseDaily' })
      await Promise.all([review, background, daily])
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
        const enabled = pi.getActiveTools()
        const branch = ctx.sessionManager.getBranch()
        const planning = sessionMode(branch) === 'plan'
        const active = enabled.filter(name => coding.has(name))
        if (!planning) codingTools ??= active
        const available = planning ? active : codingTools ?? active
        pi.setActiveTools([...enabled.filter(name => !coding.has(name)), ...available.filter(name => bot.tools.includes(name))])
        const custom = bot.settings.customStages
        const get = (role: Stage) => custom.enabled ? custom.stages[role] : undefined
        const mind = mindOf(bot.settings)
        const prompt = (role: Stage) => get(role)?.prompt.trim() || responsibilities(role, mind, !!bot.embedding && !bot.settings.autoMemory)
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
          const identity = { name: bot.name, instructions: bot.instructions, rules: bot.rule, codingProjects: bot.projects }
          const beginAction = () => {
            const actual = session().model ?? model
            actionDone = start({ role: 'action', model: { provider: actual.provider, id: actual.id }, thinkingLevel: session().thinkingLevel })
          }
          if (!cognitive) {
            beginAction()
            input = JSON.stringify({ rules: bot.rule, soul: bot.soul, projects: bot.projects, memories })
            return
          }
          const { social, character, strategy, contacts: directory } = await state.context(event.prompt)
          const persona = mind.personality ? bot.settings.persona : undefined
          const express = { ...(persona && { persona }), ...(character.length && { character }) }
          const people = directory ? { contacts: directory } : {}
          const round = { ...identity, ...people, currentTime: new Date(), recentDialogue: dialogue(branch.slice(firstRecent)), user: event.prompt,
            ...(mind.mood && { botState: await state.emotion() }), ...(bot.embedding && { memorySearchResults: memories }),
            ...(social.length && { social }), ...(strategy.length && { strategy }) }
          const understanding = await stage('understanding', prompt('understanding'), { ...round, outputFormat: get('understanding')?.outputSchema }, true, event.images)
          const schema = get('decision')?.outputSchema?.trim()
          const extractPeople = mind.people && !schema
          const moodFormat = mind.mood ? '可选 botStateUpdate: {emotion, state}。' : ''
          const result = await stage('decision', prompt('decision'), { ...round, understanding, ...express,
            outputFormat: schema || (extractPeople ? '仅返回 JSON，decision 为本轮行动方案字符串。' + moodFormat + peopleFormat(mind)
              : mind.mood ? '自然语言；更新情绪时可返回含 botStateUpdate: {emotion, state} 的 JSON。' : '自然语言') })
          const parsed = structured<{ decision?: string; contacts?: PeopleUpdate; botStateUpdate?: { emotion?: string; state?: string } }>(result)
          if (mind.people) contacts = parsed?.contacts
          const decision = extractPeople && typeof parsed?.decision === 'string' ? parsed.decision : result
          const mood = parsed?.botStateUpdate
          if (mind.mood && mood) await state.saveMood(mood)
          source = { understanding, decision }
          await writeAtomicJson(file('cognition'), { ...source, time: Date.now(), recalled: memories.map(({ id, revision }) => ({ id, revision })) })
          input = JSON.stringify({ ...identity, ...people, ...source, ...express, ...(bot.embedding && { memorySearchResults: memories }), currentTime: new Date(), outputFormat: get('action')?.outputSchema })
          beginAction()
        }
        if (!cognitive) return { systemPrompt: `${event.systemPrompt}\n${bot.instructions}\n个人工具箱：${join(paths.files, 'tools')}` }
        return { systemPrompt: bot.settings.autoMemory && bot.embedding
          ? prompt('action') + '\n记忆代理按近期对话窗口批量提炼，无需申请。'
          : prompt('action') }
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
        if (automatic()) {
          if (await batch(sid, branch, firstRecent, bot.settings.contextTurns, extract, turn)) return
        } else {
          if (cognitive && tasks.length) {
            try { await refine(turn, false) }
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
      await Promise.all([workers.close(), review, background, daily])
    })
    runReflection = reflectNow
  }
  return { extension, compact: () => compact(), reflect: () => runReflection
    ? runReflection() : Promise.reject(new Error('智能体会话尚未就绪')), tools: cognitive ? [search, memoryTool, workers.tool, plugins.tool] : [plugins.tool],
    async selection(runtime: ModelRuntime) {
      await register(runtime)
      const model = select(runtime, actionModel())
      const level = botThinkingLevel(bot.settings, 'action')
      return { model, thinkingLevel: level ? clampThinkingLevel(model, level) : cognitive ? getSupportedThinkingLevels(model)[0] : undefined }
    }
  }
}
