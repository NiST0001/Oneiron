import { AsyncLocalStorage } from 'node:async_hooks'
import { randomUUID } from 'node:crypto'
import { basename, dirname, join } from 'node:path'
import { createAssistantMessageEventStream, contentText, clampThinkingLevel, getSupportedThinkingLevels, type AssistantMessage, type Usage } from '@earendil-works/pi-ai'
import type { SessionManager, AgentSession, ExtensionContext, ExtensionFactory, ModelRuntime } from '@earendil-works/pi-coding-agent'
import { BotTurn } from './runtime/turn'
import { privateOutcome, toolIssue } from './feedback/outcome'
import { memoryPolicy } from './feedback/memory-policy'
import { pendingPlans, reviewPlans } from './feedback/plans'
import { canPlan, initiative, publishInitiative, scheduleActivity, type Immediate } from './autonomy/initiative'
import { decideActivity } from './autonomy/decision'
import { botThinkingLevel, mindOf } from '../../shared/bots'
import type { Bot, BotChannel, BotRun, BotTurnEntry, Fact, WakePlan } from '../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../atomic-json-file'
import { emptyUsage, type createSubagentRunner, type SubagentResult } from '../agent/subagents'
import { sessionMode } from '../agent/wire'
import { dailyDelay, localDay } from '../memory/maintenance'
import type { ChannelMemory, GroupTurn } from './groups'
import { groupContext } from './groups/context'
import { ReadyWindows, type Ticket, type WindowInput } from './perception/windows'
import { setImmediate as nextDispatch } from 'node:timers/promises'
import { routeGroupMedia } from './perception/media'
import { observePrivateTurn, commitPrivateContacts } from './feedback/private'
import { NativeMedia } from '../multimodal/runtime'
import { runGroupTurn } from './groups/runtime'
import { dialogueTime, localTime } from './perception/time'
import { perceptionNotes } from './thinking/deliberation'
import { groupActivity, type GroupCommand } from './groups/activity'
import { actionContext, botContext } from './perception/context'
import { sharedWindow, type CurrentTopic, type WindowMessage } from './perception/shared-window'
import type { GroupHistory } from '../../shared/bots'
import { trackExtraction } from './feedback/memory-history'
import { memoryBatch, type ExtractMemory } from './feedback/memory-batch'
import { conversation, groupEvidence, privateExperience, wakeExperience } from './perception/experience'
import { audience, destination, sentReceipt } from './feedback/audience'
import type { Psyche } from './thinking/psyche'
import { dialogueEntry } from './perception/dialogue'
import { reflecting } from './repository'
import { botStoragePaths } from './storage-layout'
import { thinkWindows } from './thinking/decision'
import { recentLinkPeers } from './thinking/people'
import { botState } from './evolution/reflection'
import { wakeAction, wakeContext, WakeTurn, type WakeRecord } from './autonomy/wake'
import { managedSessions } from './action/workers'
import { registerLocalModels } from './local-models'
import { isMessageProvider } from '../../shared/desktop-protocol/bot-channels'
import { guestOperations } from './channels/onebot11/manage'
import { botTools, toolGuidance } from './action/tools'
import { pauseReply, replyLines, replyPreview } from './channels/replies'
import { remainingProposals, relationshipTool, type RelationshipReceipt } from './action/relationship-tool'
import { pluginDispatcher } from './plugins'
import { actionModel, actionPrompt, selectModel, stagePrompts, stageRunner, trackRun } from './runtime/stages'
import { cognitiveExtraction } from './feedback/extraction'

export { trackRun, perceptionNotes }

const coding = new Set(['read', 'grep', 'find', 'ls', 'write', 'edit', 'bash', 'powershell'])
function turnEntries(ctx: ExtensionContext, after?: string | null) {
  const branch = ctx.sessionManager.getBranch()
  return after ? branch.slice(branch.findIndex(e => e.id === after) + 1) : branch
}

export async function readBotProfile(call: BotChannel) {
  const bot = await call({ action: 'profile' }) as Bot
  return memoryPolicy(bot).enabled ? bot : { ...bot, embedding: null }
}

export async function createBotRuntime(call: BotChannel, sessionPath: string, session: () => AgentSession, models: () => ModelRuntime,
  runChild: ReturnType<typeof createSubagentRunner>, agentDir: string, extensions: string[], enabled: (name: string) => boolean, initial?: Bot) {
  const paths = botStoragePaths(dirname(dirname(sessionPath)))
  const file = (name: string) => join(paths.runtime, name + '.json')
  const profile = () => readBotProfile(call)
  let bot = initial ?? await profile()
  const splitReplies = new WeakSet<AssistantMessage>()
  let channelTurn: string | undefined
  const imageTurn = new AsyncLocalStorage<GroupTurn>()
  let round = new BotTurn()
  let activeWake: WakeTurn | undefined
  const planActivity: BotChannel = async (op, signal) => {
    const result = await call(op, signal)
    if (activeWake && op.action === 'wakeup' && op.edit.operation !== 'list') {
      activeWake.link(result as { changedId?: string; plans: WakePlan[] },
        activeWake.immediate && op.edit.operation === 'schedule' && op.edit.continueGoal)
    }
    return result
  }
  const social: BotChannel = async (operation, signal) => {
    const turn = imageTurn.getStore()
    if (turn?.externalChannel && !turn.channelOwner && (operation.action === 'channelManage' || operation.action === 'outreach') &&
      operation.request.operation === 'accounts') return [{ provider: turn.channelProvider, appId: turn.channelAppId }]
    if (turn?.externalChannel && !turn.channelOwner && operation.action === 'channelManage' &&
      !Object.hasOwn(guestOperations, operation.request.operation)) {
      throw new Error('此操作仅供主人和内部会话使用')
    }
    if (turn?.externalChannel && !turn.channelOwner && operation.action === 'channelConnection') throw new Error('仅主人可操作消息渠道')
    const target = cognitive && memoryPolicy(bot).enabled ? destination(operation) : undefined
    if (activeWake && (operation.action === 'channelConnection' || operation.action === 'channelManage' || operation.action === 'replyImage' || operation.action === 'channelChat' ||
      ((operation.action === 'group' || operation.action === 'outreach') && operation.request.operation === 'send'))) {
      const { wakeup } = await profile()
      if (!wakeup?.enabled) throw new Error('自主活动已关闭')
      if (target?.person && await state.paused(target.person, activeWake.psyche?.contact))
        throw new Error('对方尚未回应或希望暂停，暂缓主动联系')
    }
    signal?.throwIfAborted()
    const result = await call(operation, signal)
    const receipt = sentReceipt(target, result)
    if (receipt && receipt.room !== turn?.group.id) {
      if (activeWake) activeWake.receipts.push({ ...receipt, written: target?.written })
      else await state.recordSent({ ...receipt, written: target?.written }, round.contact).catch(error => console.warn('记录主动联系失败', error))
    }
    if (turn?.externalChannel && !turn.channelOwner && (operation.action === 'channelChat' || operation.action === 'replyImage') &&
      operation.request.operation === 'download' && operation.request.output) {
      return { ...result as object, path: basename(operation.request.output) }
    }
    return result
  }
  const cognitive = bot.settings.mode === 'cognition'
  // Pi has accepted the user message by agent_start. Finish its loop locally
  // without a provider request, tool calls, or a cancellation receipt.
  function bindPrivateStream(agent: Pick<AgentSession['agent'], 'streamFunction'>) {
    if (!cognitive) return
    const stream = agent.streamFunction
    agent.streamFunction = (model, context, options) => {
      if (!round.endTurn) return stream(model, context, options)
      const local = createAssistantMessageEventStream()
      const message: AssistantMessage & { oneironEndTurn: true } = { role: 'assistant', oneironEndTurn: true,
        api: model.api, provider: model.provider, model: model.id, timestamp: Date.now(), content: [], stopReason: 'stop', usage: emptyUsage() }
      if (options?.signal?.aborted) local.push({ type: 'error', reason: 'aborted', error: { ...message, stopReason: 'aborted' } })
      else local.push({ type: 'done', reason: 'stop', message })
      return local
    }
  }
  const state = botState(paths.runtime, call, Math.random, () => mindOf(bot.settings), async () => {
    if (reflecting(bot)) await call({ action: 'thought.changed' }).catch(error => console.warn('更新自发思维时机失败', error))
  })
  const conversationModel = () => bot.conversationModel ?? actionModel(bot)
  const register = (runtime: ModelRuntime) => registerLocalModels(runtime, [bot.conversationModel ?? null, bot.model, ...Object.values(bot.settings.models),
    bot.settings.memoryProfile.model, bot.settings.workerProfile.model])
  const perceptionMedia = cognitive ? {
    store: new NativeMedia(),
    model: () => selectModel(models(), bot.settings.models.understanding ?? bot.model),
    decisionVision: () => selectModel(models(), bot.settings.models.decision ?? bot.model).input.includes('image')
  } : undefined
  const plugins = pluginDispatcher(bot.cwd, agentDir, extensions, enabled)
  const preparePlugins = () => session().getActiveToolNames().includes(plugins.tool.name)
    ? plugins.prepare(bot.pluginIds) : Promise.resolve('')
  const start = (details: Omit<BotRun, 'started' | 'status'>) => trackRun(call, details)
  const workers = managedSessions(paths, call, () => bot, models, runChild, preparePlugins, start)
  const fetchFacts = (query: string, signal?: AbortSignal) => call({ action: 'recall', query }, signal) as Promise<Fact[]>
  const recall = async (query: string, target = round.memories) => {
    const found = await fetchFacts(query)
    for (const item of found) if (!target.some(m => m.id === item.id)) target.push(item)
    return found
  }
  let relationshipScope: { turn: string; peers?: string[]; linkPeers?: string[]; existingOnly?: boolean }
  const relationships = relationshipTool(call, () => mindOf(bot.settings), async (id, update) => {
    const scope = relationshipScope
    const saved = await call({ action: 'people', update, source: { ...scope, turn: scope.turn + ':tool:' + id } }) as RelationshipReceipt
    if (scope === relationshipScope) {
      round.contacts = remainingProposals(round.contacts, saved)
      if (!scope.peers && !scope.turn.startsWith('wake:')) {
        for (const prior of round.earlierContacts) prior.update = remainingProposals(prior.update, saved)
      }
    }
    return saved
  })
  let compact: () => Promise<string>
  let group: GroupCommand
  let wake: (id: string, stop?: boolean) => Promise<string>
  let runReflection: (() => Promise<string>) | undefined
  const extension: ExtensionFactory = pi => {
    let timer: NodeJS.Timeout | undefined
    let daily: Promise<void> | undefined, lastDay: number | undefined
    let review: Promise<void> | undefined, background: Promise<void> | undefined
    let waking: Promise<string> | undefined
    let controller = new AbortController()
    let member: ReturnType<typeof groupActivity> | undefined
    const appendUsage = (record: Parameters<typeof pi.appendUsage>[0], coverage?: SubagentResult['costCoverage'], owner: typeof member | null = member) => {
      owner?.record(record.usage, coverage)
      pi.appendUsage(record)
    }
    let input = ''
    let priorLeaf: string | null
    let foreground: AbortSignal | undefined
    let codingTools: string[] | undefined
    let actionDone: ReturnType<typeof start> | undefined
    let previousModel = conversationModel(), previousLevel = botThinkingLevel(bot.settings, 'action')

    const stages = stageRunner(call, models, runChild,
      () => ({ bot, foreground, signal: controller.signal, member, channelTurn, runtime: paths.runtime }), appendUsage)
    const { runStage, memberAction } = stages
    const report = (ctx: ExtensionContext, e: unknown) => {
      const text = e instanceof Error ? e.message : String(e)
      ctx.ui.notify(text, 'error')
      return writeAtomicJson(file('last-error'), { text, time: Date.now() })
    }
    async function collect(entries?: BotTurnEntry[]) {
      if (entries) member?.retaining()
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
    const batch = memoryBatch(file('memory-batch'), cognitive, () => !bot.settings.channelIndependentContext)
    const groupHistory = async (except?: string) =>
      (await call({ action: 'recentGroups', except }) ?? []) as GroupHistory[]
    const recentWindow = async (sid: string, branch: ReturnType<typeof turnEntries>, history: GroupHistory[],
      incoming?: WindowMessage, current?: CurrentTopic) =>
      sharedWindow(branch, await batch.start(sid, branch), await batch.afterTime(sid), bot.settings,
        history, bot.botId, incoming, current)
    let privateHistory: GroupHistory[] = []
    const automatic = () => memoryPolicy(bot).automatic
    // A private review survives foreground cancellation. Compact and shutdown
    // drain the reviews, including their journal updates and error reports.
    const memorySignal = new AbortController().signal
    const pendingMemory = new Set<Promise<void>>()
    function detach(ctx: ExtensionContext, work: Promise<boolean>) {
      const pending = settleJsonQueue(work.catch(error => report(ctx, error)))
      pendingMemory.add(pending)
      void pending.then(() => pendingMemory.delete(pending))
    }
    function extractor(requested = false): ExtractMemory {
      const model = bot.settings.memoryProfile.model ?? (cognitive ? bot.model : null)
      const warn = (error: unknown) => console.warn('记录提炼历史失败', error)
      if (!cognitive) return trackExtraction(paths.runtime, model, entries => collect(entries), warn)
      const extract = cognitiveExtraction(call, state, runStage, {
        profile: bot, owner: member, signal: member ? controller.signal : memorySignal,
        wakeActive: !!activeWake, automatic: automatic(),
        request: requested ? round.memoryRequest() : undefined
      })
      return trackExtraction(paths.runtime, model, extract, warn)
    }
    function finishMemory(sid: string, branch: ReturnType<typeof turnEntries>,
      window: Pick<ReturnType<typeof sharedWindow>, 'first' | 'keys'>, turn: BotTurnEntry[], extra?: Parameters<typeof batch>[8]) {
      const requested = cognitive && round.tasks.length > 0
      const mode = automatic() ? requested ? 'request' : 'auto' : requested ? 'single' : 'defer'
      return batch(sid, extra?.scope ? [] : branch, window.first, bot.settings.contextTurns, extractor(requested), turn, mode, window.keys, extra)
    }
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
      if (source === 'oneiron-bot-reply') splitReplies.add(message)
      const entryId = action.sessionManager.appendMessage(message)
      action.agent.state.messages = [...action.agent.state.messages, message]
      pi.appendEntry(source, { entryId })
      return entryId
    }

    const groupMedia = {
      model: () => perceptionMedia?.model() ?? selectModel(models(), actionModel(bot)),
      registry: () => session().extensionRunner!.createCommandContext().modelRegistry,
      appendUsage, decisionVision: perceptionMedia?.decisionVision
    }

    async function readWindow(ticket: Ticket): Promise<WindowInput> {
      const { signal } = ticket.controller
      const context = await groupContext(ticket.turn, true, signal)
      signal.throwIfAborted()
      const native = await routeGroupMedia(context, signal, groupMedia)
      signal.throwIfAborted()
      const { recent, currentIndex, updates, room, images } = context
      const current = room.reading ? [...recent.filter(line => line.inBatch), ...updates] : recent.slice(currentIndex)
      if (bot.embedding) ticket.memories = await fetchFacts(current.map(line => line.name + '：' + line.text).join('\n'), signal)
      // The live room can include observed messages absent from the shared journal.
      const sid = session().extensionRunner!.createCommandContext().sessionManager.getSessionId()
      const prior = sharedWindow([], 0, await batch.afterTime(sid), bot.settings, [], bot.botId, undefined,
        { turn: ticket.turn, context }).recent
      ticket.context = context
      return { recentDialogue: [...prior, ...current], room, images, native, pictures: context.pictures }
    }

    async function checkPlans(ctx: ExtensionContext, reviews: Psyche['planReviews'], entries: ReturnType<typeof turnEntries>,
      current = false, delivered?: string) {
      if (!reviews?.length || !canPlan(bot, pi.getActiveTools())) return
      try {
        const latest = await profile()
        if (!canPlan(latest, pi.getActiveTools())) return
        const plans = bot.wakeup?.plans?.filter(p => p.id !== activeWake?.id &&
          latest.wakeup?.plans?.some(now => now.id === p.id && now.updatedAt === p.updatedAt && !now.interrupted))
        await reviewPlans(planActivity, plans, reviews, entries, current, delivered)
      } catch (error) { await report(ctx, error) }
    }

    async function think(user: string, recentDialogue: unknown[], options: Omit<WindowInput, 'user' | 'recentDialogue'> & { ticket?: Ticket } = {}) {
      const { room, ticket } = options
      const reading = room?.reading
      const isolated = ticket && isolatedChannel(ticket.turn)
      const reusable = isolated ? undefined : ticket?.prepared
      const signal = foreground ?? controller.signal
      const others = activeWake || reusable || isolated ? []
        : await inbox.collect(readWindow, !!bot.settings.channelIndependentContext, signal)
      const thought = await thinkWindows({ user, recentDialogue, ...options }, others, reusable, {
        bot, state, runStage, signal, decisionVision: perceptionMedia!.decisionVision,
        canSchedule: canPlan(bot, pi.getActiveTools()),
        wakeActive: !!activeWake, currentWake: activeWake?.id, drive: activeWake?.drive, turn: round
      })
      if (!thought.plan) return { waitSeconds: thought.waitSeconds }
      const { plan, mind, identity, seconds, channelRequest, snapshot, actionFormat } = thought
      let botState = thought.botState
      if (channelRequest && typeof plan.memoryRequest === 'string' && plan.memoryRequest.trim()) round.tasks.push(plan.memoryRequest.trim())
      if (mind.memory) {
        const raw = plan.psyche as Psyche | undefined
        const emotion = plan.mood?.emotion || botState?.emotion
        const moodAnchor = mind.mood && emotion && raw?.moodId && round.memories.some(m => m.id === raw.moodId)
          ? { emotion, id: raw.moodId } : undefined
        const change = raw || plan.endTurn ? { ...raw, moodAnchor, listening: !!plan.endTurn } : undefined
        round.contact = change?.contact
        if (activeWake) activeWake.psyche = change
        else if (ticket) {
          ticket.controller.signal.throwIfAborted()
          round.effort = { load: change?.load, interest: change?.interest, sameInterest: change?.sameInterest }
          // Read and learn now. Only a confirmed message counts as taking part.
          if (!plan.endTurn) round.participation = { cost: 0, load: change?.load }
          await state.record('chat', { input: { ...change, listening: true }, speakers: audience(ticket.turn),
            work: plan.endTurn ? round.takeWork() : undefined, pending: round.participation })
        } else round.privatePsyche.push(change)
      }
      if (mind.people) round.contacts = plan.contacts
      if (mind.mood && plan.mood) botState = await state.saveMood(plan.mood)
      round.source = thought.source
      if (snapshot) await writeAtomicJson(file('cognition'), { understanding: snapshot.understanding, decision: snapshot.decision,
        time: Date.now(), recalled: snapshot.facts.map(({ id, revision }) => ({ id, revision })) })
      if (activeWake) {
        const choice = decideActivity(plan, true)
        if (choice.kind !== 'now') return { autonomous: choice } as const
      }
      if (plan.endTurn) return { endTurn: true } as const
      return { ...identity, botState, currentTime: localTime(new Date(), seconds), decision: plan.output, ...(plan.toolsOnly && { toolsOnly: true }), outputFormat: actionFormat,
        ...(reading && { targets: reading.targets, replySeq: plan.replySeq }) }
    }

    // Wakeups and group replies both use the active member's tools and model
    // in an in-memory conversation, with a single usage and activity receipt.
    const inbox = new ReadyWindows()
    const isolatedChannel = (turn: GroupTurn) => !!turn.externalChannel &&
      (!turn.channelOwner || !!bot.settings.channelIndependentContext || (!turn.channelRoom && !isMessageProvider(turn.channelProvider)))
    const waiting = new Map<string, () => void>()
    group = async (argument, stop, progress) => {
      if (stop) {
        waiting.get(argument)?.()
        if (argument === member?.id) controller.abort()
        return ''
      }
      const ctx = session().extensionRunner?.createCommandContext()
      const turn = JSON.parse(argument) as GroupTurn
      if (!ctx) return 'busy'
      const ticket: Ticket = { turn, controller: new AbortController() }
      const shared = cognitive && !turn.delivery && !isolatedChannel(turn) && turn.member.botId === bot.botId
      if (shared || turn.externalChannel || turn.delivery) {
        // Wait inside the captured SDK session, so a busy check cannot race a new turn.
        const cancelled = new Promise<void>(resolve => waiting.set(turn.id, () => {
          waiting.delete(turn.id)
          inbox.cancel(ticket)
          resolve()
        }))
        let waited = false
        try {
          if (shared) {
            inbox.add(ticket)
            await nextDispatch()
            if (!waiting.has(turn.id)) return JSON.stringify({ text: '', error: 'cancelled' })
          }
          while (waking || review || background || daily || !ctx.isIdle()) {
            waited = true
            progress?.({ stage: 'busy' })
            const current = waking ?? review ?? background ?? daily ?? session().waitForIdle()
            await Promise.race([current.catch(() => {}), cancelled])
            if (!waiting.has(turn.id)) return JSON.stringify({ text: '', error: 'cancelled' })
          }
          if (ticket.error) return JSON.stringify({ text: '', error: ticket.error })
          if (waited && turn.reading && !turn.delivery && !ticket.prepared) return JSON.stringify({ text: '', refresh: true })
        } finally {
          inbox.remove(ticket)
          waiting.delete(turn.id)
          // The sender releases temporary files when its command returns.
          if (ticket.controller.signal.aborted && ticket.reading) await Promise.allSettled([ticket.reading])
        }
      }
      if (!ctx.isIdle() || foreground || waking || review || background || daily) return 'busy'
      if (turn.externalChannel && turn.expires !== undefined && Date.now() >= turn.expires) return JSON.stringify({ text: '', error: 'expired' })
      controller = ticket.controller
      const active = controller, { signal } = active
      const activity = groupActivity(turn, signal, turn.externalChannel ? undefined : progress)
      member = activity
      progress?.({ stage: 'starting' })
      const run = async () => {
        bot = await profile()
        if (bot.botId !== turn.member.botId) throw new Error('群成员已变更')
        await register(models())
        applyCodingTools(ctx)
        foreground = signal
        round = new BotTurn()
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        let window: Pick<ReturnType<typeof sharedWindow>, 'first' | 'keys'>
        const isolated = turn.delivery?.memory.independent ?? isolatedChannel(turn)
        if (isolated) ticket.context = undefined
        const localWindow = () => ({ first: 0, keys: turn.messages.map(m => `group:${turn.group.id}:${m.seq}`) })
        if (turn.delivery) {
          const { memory, sent } = turn.delivery
          if (sent && memory.participation) await state.delivered(memory.participation, audience(turn))
          if (memory.participationOnly || !bot.embedding) return { text: '' }
          const entries = conversation(memory.input, turn.id, sent ? turn.delivery.attributed ?? sent : undefined)
          window = memory.window ?? (isolated ? localWindow() : await recentWindow(sid, branch, await groupHistory()))
          if (memoryPolicy(bot).modelMemory) {
            round.tasks.push(...memory.tasks)
            round.source = memory.source
            if (memory.memories) round.memories.push(...memory.memories)
          }
          signal.throwIfAborted()
          await finishMemory(sid, branch, window, entries, {
            evidence: memory.evidence, channel: turn.externalChannel, scope: isolated ? turn.group.id : undefined,
            shared: !isolated && !bot.settings.channelIndependentContext, continuation: memory.continuation
          })
          return { text: '' }
        }
        const plugins = turn.externalChannel && !turn.channelOwner ? '' : await preparePlugins()
        let action: SessionManager | undefined
        let native = ticket.context ? (await ticket.reading)?.native : undefined
        let channelMemory: ChannelMemory | undefined
        const result = await runGroupTurn(turn, bot, signal, {
          call,
          async history(context) {
            if (!ticket.context) native = await routeGroupMedia(context, signal, groupMedia)
            if (isolated) {
              window = localWindow()
              return context.recent.slice(0, context.currentIndex).filter(line => !line.inBatch)
            }
            const history = await groupHistory(turn.externalChannel ? undefined : turn.group.id)
            const shared = await recentWindow(sid, branch, history, undefined, { turn, context })
            window = shared
            if (automatic()) {
              await batch(sid, branch, window.first, bot.settings.contextTurns, extractor(), undefined, 'auto', window.keys)
                .catch(error => report(ctx, error))
              round.memories.length = 0
            }
            return shared.recent
          },
          async prepare({ query, recent, room, images, pictures }) {
            if (cognitive && mindOf(bot.settings).memory && !ticket.prepared) round.workStarted = Date.now()
            if (ticket.context && ticket.memories) round.memories.push(...ticket.memories)
            else if (bot.embedding && query) await recall(query)
            if (!cognitive) return { details: { currentTime: localTime(), projects: bot.projects, memories: round.memories } }
            const result = await think(query, recent, { images, room, native, ticket, pictures })
            if ('waitSeconds' in result) {
              const work = round.takeWork()
              if (work) await state.recordWork(work)
              return { details: {}, waitSeconds: result.waitSeconds }
            }
            if (result.endTurn) return { details: {}, endTurn: true, contacts: round.contacts }
            relationshipScope = { turn: turn.id, peers: room.roster.filter(m => m.id !== 'self').map(m => m.id),
              linkPeers: recentLinkPeers(recent), ...(turn.externalChannel && !turn.channelOwner && { existingOnly: true }) }
            return { details: result, get contacts() { return round.contacts }, prompt: stagePrompts(bot).prompt('action') }
          },
          async respond(label, instruction, payload, project, images) {
            const prompt = actionPrompt(bot, 'group', instruction)
            if (turn.externalChannel && isMessageProvider(turn.channelProvider)) channelTurn = turn.id
            const run = () => memberAction('group', label, plugins, prompt, payload, signal, project, images, turn.externalChannel ? turn : undefined, cognitive ? undefined : native)
            // A shared decision's caller already accounted for perception and thinking.
            if (cognitive && mindOf(bot.settings).memory) round.workStarted ??= Date.now()
            const { reply, text, workerSession, tools } = await imageTurn.run(turn, run)
            action = workerSession
            const work = round.takeWork(tools.used)
            if (work) work.pending = round.participation
            if (reply.status === 'completed' && cognitive && memoryPolicy(bot).enabled && tools.succeeded) {
              await state.record('tool', { input: round.effort, work })
            } else if (work) await state.recordWork(work, round.effort)
            if (reply.status !== 'completed') throw new Error(reply.text)
            return text
          },
          async remember(entries, multiple) {
            const participation = round.participation
            const deferred = bot.embedding && (turn.externalChannel || multiple) && entries.length > 1
            if (participation && !deferred) channelMemory = { independent: !!isolated, participation,
              participationOnly: true, input: entries[0]!, tasks: [] }
            if (!bot.embedding) return
            const items = (cognitive || turn.reading) && action
              ? groupEvidence(entries[0]!, action.getBranch(), turn.externalChannel) : undefined
            if (deferred) {
              channelMemory = { independent: !!isolated, participation, window: { first: window.first, keys: window.keys },
                input: entries[0]!, evidence: items, tasks: round.tasks.slice(),
                ...(round.tasks.length && { source: round.source, memories: round.memories.slice() }) }
              return
            }
            signal.throwIfAborted()
            await finishMemory(sid, branch, window, entries, {
              evidence: items,
              channel: turn.externalChannel, scope: isolated ? turn.group.id : undefined
            })
          }
        }, ticket.context)
        return { ...result, channelMemory }
      }
      waking = run().then(
        result => JSON.stringify({ ...result, usage: activity.usage }),
        error => JSON.stringify({ text: '', error: error instanceof Error ? error.message : String(error), usage: activity.usage })
      )
      try { return await waking } finally {
        channelTurn = undefined
        member = undefined
        foreground = undefined
        waking = undefined
        if (controller === active) controller = new AbortController()
      }
    }

    wake = async (id, stop) => {
      if (stop) {
        if (id === activeWake?.id) controller.abort()
        return ''
      }
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx || !ctx.isIdle() || foreground || waking || review || background || daily) return 'busy'
      return runWake(ctx, new WakeTurn(id))
    }

    async function runWake(ctx: ExtensionContext, wakeTurn: WakeTurn, immediate?: Immediate, authorized?: Bot) {
      const active = controller, { signal } = active
      const { id } = wakeTurn
      if (immediate) wakeTurn.psyche = { planReviews: immediate.planReviews, load: immediate.load, fulfill: immediate.fulfill, contact: immediate.contact, habit: immediate.habit,
        disclosure: immediate.disclosure, release: immediate.release }
      let record: WakeRecord | undefined
      let rested = false
      let work: ReturnType<BotTurn['takeWork']>
      const run = async () => {
        const current = authorized ?? await profile()
        if (!ctx.isIdle() || active !== controller || signal.aborted || daily) return 'busy'
        if (!immediate?.message && !current.wakeup?.enabled) return 'disabled'
        const plan: WakePlan | null = immediate ? null : await call({ action: 'wake.claim', id }) as WakePlan | null
        const started = Date.now()
        if (immediate) {
          record = { started, source: immediate.source, decision: 'now', intent: immediate.intent, immediateGoalId: immediate.goalId }
        } else if (plan) {
          record = { started, source: '计划唤醒', intent: plan.intent, scheduled: plan.at, previousId: plan.previousId }
        } else return 'retired'
        signal.throwIfAborted()
        bot = current
        if (immediate?.message) {
          // The review action stage already wrote this reply. Its grant covers only publication.
          const sent = await publishInitiative(immediate.message, false,
            text => publish(text, stages.answeredBy!, 'oneiron-bot-reflection'))
          if (sent.receipt) {
            wakeTurn.receipts.push(sent.receipt)
            await checkPlans(ctx, immediate.planReviews, [], true, immediate.message)
          }
          record.message = immediate.message
          record.summary = '已主动私聊'
          return 'completed'
        }
        foreground = signal
        round = new BotTurn()
        await register(models())
        applyCodingTools(ctx)
        const workerPlugins = await preparePlugins()
        const branch = ctx.sessionManager.getBranch()
        const { recent } = await recentWindow(ctx.sessionManager.getSessionId(), branch, await groupHistory())
        if (cognitive && mindOf(bot.settings).memory) {
          wakeTurn.drive = await state.status(id, immediate?.goalId)
          const goal = wakeTurn.drive.activeGoal
          if ((immediate?.goalId && !goal) || (goal && goal.status !== 'active')) {
            record.summary = '长期目标已暂停或结束，跳过本次活动'
            return 'completed'
          }
        }
        relationshipScope = { turn: 'wake:' + id, linkPeers: recentLinkPeers(recent) }
        const prepare = async (pending: WakePlan) => {
          const { intent, progress } = wakeContext(paths.runtime, pending)
          if (bot.embedding) await recall([intent, bot.instructions, bot.soul].filter(Boolean).join('\n'))
          signal.throwIfAborted()
          return cognitive ? think(intent, recent)
            : { memories: round.memories, intent, previous: progress?.previous, previousSummary: progress?.summary, now: localTime(), projects: bot.projects, recentDialogue: dialogueTime(recent) }
        }
        // Spontaneous thoughts have already perceived and decided in this same review.
        round.workStarted = Date.now()
        const details = immediate ? { decision: immediate.decision, intent: immediate.intent } : await prepare(plan!)
        signal.throwIfAborted()
        if (!immediate && wakeTurn.psyche?.planReviews) {
          await checkPlans(ctx, wakeTurn.psyche.planReviews, branch)
          signal.throwIfAborted()
        }
        const key = 'wake:' + id
        const saveContacts = async () => {
          if (cognitive && round.contacts && mindOf(bot.settings).people) {
            const linkPeers = recentLinkPeers(recent)
            await call({ action: 'people', update: round.contacts, source: { turn: key, ...(linkPeers.length && { linkPeers }) } }).catch(error => report(ctx, error))
          }
        }
        if ('autonomous' in details && details.autonomous) {
          const choice = details.autonomous
          record.decision = choice.kind
          if (choice.kind === 'later') {
            work = round.takeWork()
            const latest = await profile()
            signal.throwIfAborted()
            const scheduled = await scheduleActivity(latest, pi.getActiveTools(), planActivity, choice, { signal })
            if (!scheduled) {
              record.error = '唤醒工具已关闭或已有相同计划，未续排'
              return 'failed'
            }
            record.summary = '已安排后续活动：' + choice.intent
          } else {
            rested = true
            record.summary = '思考后主动结束本轮'
          }
          await saveContacts()
          return 'completed'
        }
        const goal = wakeTurn.drive?.activeGoal
        record.decision = 'now'
        const action = goal ? { ...details, activeGoal: { intent: goal.intent, ...goal.stages[goal.index] } } : details
        const { reply, text, workerSession, tools, receiptSummary } = await wakeAction(bot, record, action, signal,
          pi.getActiveTools(), workerPlugins, workers, memberAction)
        work = round.takeWork(tools.used)
        signal.throwIfAborted()
        if (receiptSummary) record.summary = receiptSummary
        if (tools.incomplete.length) delete record.assessment
        if (reply.status !== 'completed') {
          record.error = reply.text
          return reply.status
        }
        const latest = await profile()
        signal.throwIfAborted()
        if (!latest.wakeup?.enabled) return 'aborted'
        let entryId: string | undefined
        if (cognitive && memoryPolicy(latest).enabled && tools.succeeded) await state.recordTools(tools.names, wakeTurn.psyche?.fulfill)
        signal.throwIfAborted()
        if (text && !reply.answeredBy) {
          record.error = '缺少唤醒消息的模型信息，消息未发送。'
          return 'failed'
        }
        if (text && reply.answeredBy) {
          const paused = cognitive && memoryPolicy(latest).enabled && await state.paused('user', wakeTurn.psyche?.contact)
          signal.throwIfAborted()
          const { receipt, spoken } = await publishInitiative(text, paused,
            message => publish(message, reply.answeredBy!, 'oneiron-bot-wakeup'))
          if (receipt) {
            entryId = receipt.id
            wakeTurn.receipts.push(receipt)
          }
          if (spoken) record.message = text
        }
        if (workerSession && !tools.incomplete.length && wakeTurn.psyche?.planReviews) {
          const results = workerSession.getBranch().filter(e => e.type !== 'message' || e.message.role !== 'assistant' || e.message.stopReason === 'toolUse')
          await checkPlans(ctx, wakeTurn.psyche.planReviews, results, true, record.message)
        }
        if (wakeTurn.psyche?.habit && !tools.succeeded && !wakeTurn.receipts.length) delete wakeTurn.psyche.habit
        await saveContacts()
        // Keep wake evidence independent of private/group turn counters and user messages.
        if (latest.embedding && (automatic() || round.tasks.length) && !signal.aborted) {
          const requested = round.tasks.length > 0
          const extract = extractor(requested)
          if (cognitive) {
            const { entries, evidence } = wakeExperience(key, record, workerSession.getBranch(), workers.results)
            detach(ctx, batch.queue(async () => {
              await extract(entries, requested, evidence, 'wake')
              return true
            }))
          } else if (entryId) {
            const entry = ctx.sessionManager.getBranch().find(e => e.id === entryId)
            const message = entry && dialogueEntry(entry)
            if (message) await extract([message], false, [], 'wake')
          }
        }
        return 'completed'
      }
      activeWake = wakeTurn
      waking = (async () => {
        let status = 'failed'
        try { status = await run(); return status }
        catch (error) {
          if (active.signal.aborted) { status = 'aborted'; return status }
          if (record) record.error = String(error)
          await report(ctx, error)
          return status
        } finally {
          if (record) {
            const outcome = wakeTurn.finish(paths.runtime, record, status, actionModel(bot))
            // A prepared private reply settles with its original thought and receipt.
            if (!immediate?.message && cognitive && memoryPolicy(bot).enabled) {
              const psyche = wakeTurn.psyche
              const sentOnly = wakeTurn.receipts.length && psyche ? { contact: psyche.contact, fulfill: psyche.fulfill,
                disclosure: psyche.disclosure, release: psyche.release } : undefined
              await state.record(rested ? 'rest' : 'wake', { input: status === 'completed' ? psyche : sentOnly,
                sent: wakeTurn.receipts, wake: outcome, work })
                .catch(error => console.warn('更新自主活动状态失败', error))
            }
          }
        }
      })()
      try { return await waking } finally {
        activeWake = undefined
        if (!immediate && controller === active) controller = new AbortController()
        waking = undefined
        foreground = undefined
      }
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
        if (waking || foreground || active !== controller) return '当前会话不空闲，跳过本次自发思维'
        bot = current
        if (!reflecting(bot)) return '当前未开启自发思维或缺少嵌入模型'
        if (bot.wakeup?.next && bot.wakeup.next.at <= Date.now()) return '已有到期唤醒计划，稍后再思考'
        if (!ctx.isIdle() || review || background || pendingMemory.size || daily) return '当前会话不空闲，跳过本次自发思维'
        await register(models())
        if (waking || foreground || active !== controller) return '当前会话不空闲，跳过本次自发思维'
        const branch = ctx.sessionManager.getBranch()
        const lastUser = branch.findLast(e => e.type === 'message' && e.message.role === 'user')
        const idle = () => ctx.isIdle() && !active.signal.aborted && active === controller && !foreground && !waking
        const { speak, activity } = initiative(bot, profile, idle, () => pi.getActiveTools(), planActivity,
          text => publish(text, stages.answeredBy!, 'oneiron-bot-reflection'),
          async (action, latest) => {
            const turn = new WakeTurn(randomUUID(), true)
            const status = await runWake(ctx, turn, action, latest)
            if (action.message) return { spoken: status === 'completed', receipt: turn.receipts[0] }
          })
        const work = state.review(stages.stage, bot.settings.reflection === 'proactive', speak, idle,
          mindOf(bot.settings), bot.settings.persona, bot.settings.thoughts,
          lastUser ? Date.parse(lastUser.timestamp) : undefined, {
            ...activity, pending: pendingPlans(bot.wakeup?.plans),
            reviewPlans: proposals => checkPlans(ctx, proposals, branch)
          }, active.signal)
        const outcome = work.then(result => result === 'rest' ? '自发思维休息' : '自发思维完成')
        const tracked = work.then(() => {}, () => {})
        review = tracked
        void tracked.finally(() => { if (review === tracked) review = undefined })
        return await outcome
      } catch (error) {
        if (!active.signal.aborted) { await report(ctx, error); throw error }
        return '自发思维已中止'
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
      await Promise.all(pendingMemory)
      try {
        bot = await profile()
        if (cognitive && !memoryPolicy(bot).enabled) return '请先开启长期记忆。'
        if (!bot.embedding) return '请先配置嵌入模型。'
        if (!cognitive && !bot.settings.memoryProfile.model) return '请先配置记忆提炼模型。'
        await register(models())
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        const from = await batch.start(sid, branch)
        if (!branch.slice(from).some(e => e.type === 'message' && e.message.role === 'user')
          && !await batch.hasGroups(sid) && !(await recentWindow(sid, branch, await groupHistory())).groups.length) return '近期窗口已为空。'
        const extracted = await batch(sid, branch, from, bot.settings.contextTurns, extractor(), undefined, 'manual')
        contextTurns = 0
        round = new BotTurn()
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
    function beginAction() {
      const actual = session().model ?? previousModel
      actionDone = start({ role: 'action', model: { provider: actual.provider, id: actual.id }, thinkingLevel: session().thinkingLevel })
    }
    let firstUser = true
    pi.on('message_start', async ({ message }, ctx) => {
      if (!cognitive || !input || message.role !== 'user') return
      if (firstUser) { firstUser = false; return }
      if (round.workStarted !== undefined) round.privateCuts.push(Date.now())
      try {
        const media = perceptionMedia!.store.take(contentText(message.content, ''))
        const images = typeof message.content === 'string' ? undefined : message.content.filter(part => part.type === 'image')
        const window = await recentWindow(ctx.sessionManager.getSessionId(), ctx.sessionManager.getBranch(), privateHistory, message)
        round.earlierContacts.push({ update: round.contacts, linkPeers: round.linkPeers })
        round.linkPeers = recentLinkPeers(window.recent)
        if (bot.embedding && media.text) await recall(media.text)
        relationshipScope = { turn: randomUUID(), linkPeers: round.linkPeers }
        const revised = await think(media.text, window.recent, { images, native: media.files, pictures: media.pictures,
          priorDecision: round.source?.decision ?? '' })
        round.endTurn = revised.endTurn === true
        round.toolsOnly = 'toolsOnly' in revised && revised.toolsOnly === true
        if (!round.endTurn && !actionDone) beginAction()
        input = JSON.stringify({ ...revised, amendment: '以这份修订方案为准，核对已有工具回执后继续。' })
        round.plans.push(input)
      } catch (error) { ctx.abort(); await report(ctx, error); throw error }
    })
    pi.on('context', event => {
      if (cognitive && input) return { messages: actionContext(event.messages, round.plans) }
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
      // A private prompt arriving after the shared read has started waits for
      // the current group's real action receipt instead of cancelling its tools.
      if (cognitive && member) await waking
      await settle()
      input = ''
      round = new BotTurn()
      firstUser = true
      priorLeaf = ctx.sessionManager.getLeafId()
      foreground = ctx.signal ? AbortSignal.any([ctx.signal, controller.signal]) : controller.signal
      try {
        bot = await profile()
        if (cognitive) await workers.beginTurn()
        await preparePlugins()
        await register(models())
        const model = conversationModel(), level = botThinkingLevel(bot.settings, 'action')
        // The conversation picker can change the live SDK model between turns.
        const current = session().model ?? previousModel
        const changed = current.provider !== model.provider || current.id !== model.id
        if (changed && !await pi.setModel(selectModel(models(), model))) throw new Error('智能体模型切换失败')
        if (level !== previousLevel || (changed && (cognitive || level))) {
          const settings = session().settingsManager
          pi.setThinkingLevel(level ?? (cognitive ? getSupportedThinkingLevels(selectModel(models(), model))[0]
            : settings.getModelThinkingLevel(model.provider, model.id) ?? settings.getDefaultThinkingLevel() ?? 'medium'))
        }
        previousModel = model
        previousLevel = level
        applyCodingTools(ctx)
        const branch = ctx.sessionManager.getBranch()
        const { prompt } = stagePrompts(bot)
        prepareTurn = async () => {
          const sid = ctx.sessionManager.getSessionId()
          privateHistory = await groupHistory()
          const window = await recentWindow(sid, branch, privateHistory, {
            role: 'user', content: [{ type: 'text', text: event.prompt }, ...event.images ?? []], timestamp: Date.now()
          })
          contextTurns = window.privateTurns + 1
          const shared = window.groups.length ? { groupDialogue: dialogueTime(window.groups) } : {}
          if (automatic()) {
            const work = batch(sid, branch, window.first, bot.settings.contextTurns, extractor(), undefined, 'auto', window.keys)
            if (cognitive) detach(ctx, work)
            else await work.catch(error => report(ctx, error))
          }
          if (cognitive && mindOf(bot.settings).memory) round.workStarted = Date.now()
          const media = perceptionMedia?.store.take(event.prompt)
          const text = media?.text ?? event.prompt
          if (bot.embedding && text) await recall(text)
          if (!cognitive) {
            beginAction()
            input = JSON.stringify({ currentTime: localTime(), rules: bot.rule, soul: bot.soul, projects: bot.projects, memories: round.memories, ...shared })
            return
          }
          if (mindOf(bot.settings).network) round.linkPeers = recentLinkPeers(window.recent)
          relationshipScope = { turn: randomUUID(), linkPeers: round.linkPeers }
          const decision = await think(text, window.recent, { images: event.images, native: media?.files, pictures: media?.pictures })
          round.endTurn = decision.endTurn === true
          round.toolsOnly = 'toolsOnly' in decision && decision.toolsOnly === true
          input = JSON.stringify(decision)
          round.plans.push(input)
          if (!round.endTurn) beginAction()
        }
        const hints = '\n' + toolGuidance(pi.getActiveTools(), 'private', !!bot.wakeup?.enabled)
        if (!cognitive) return { systemPrompt: `${event.systemPrompt}\n${bot.instructions}\n个人工具箱：${join(paths.files, 'tools')}${hints}` }
        return { systemPrompt: actionPrompt(bot, 'private', prompt('action')) + hints }
      } catch (error) { ctx.abort(); await report(ctx, error); throw error }
    })
    // Replace the SDK final before persistence. Only its first bubble owns model usage.
    const tails = new WeakMap<AssistantMessage, ReturnType<typeof replyLines>>()
    pi.on('message_end', ({ message }) => {
      if (!actionDone || message.role !== 'assistant') return
      const interrupted = ['length', 'aborted', 'error'].includes(message.stopReason)
      if (!interrupted && message.stopReason !== 'stop') return
      const text = contentText(message.content, '')
      if (!text.includes(interrupted ? '[[N' : '[[NEXT') && !(cognitive && text.trim() === '[[PASS]]')) return
      const [first, ...tail] = replyLines(text, interrupted)
      if (first?.text === text) return
      if (!interrupted && tail.length) tails.set(message, tail)
      const content = message.content.filter(part => part.type !== 'text')
      return { message: { ...message, content: first ? [...content, { type: 'text' as const, text: first.text }] : content } }
    })
    pi.on('turn_end', async ({ message }, ctx) => {
      if (message.role !== 'assistant' || !foreground) return
      const tail = tails.get(message)
      if (!tail) return
      tails.delete(message)
      const signal = foreground
      const { api, model, provider } = message
      const resume = round.pauseWork()
      try {
        for (const line of tail) {
          if (line.pause) await pauseReply(line.pause, signal)
          if (signal.aborted) break
          publish(line.text, { api, model, provider }, 'oneiron-bot-reply')
        }
      } catch (error) { if (!signal.aborted) await report(ctx, error) }
      finally { resume?.() }
    })
    pi.on('tool_execution_start', event => { actionDone?.progress(`正在调用 ${event.toolName}`) })
    pi.on('agent_settled', async (event, ctx) => {
      const end = Date.now()
      await workers.close()
      const records = actionDone || round.endTurn ? turnEntries(ctx, priorLeaf) : []
      const outcome = privateOutcome(records, splitReplies, round, cognitive, !!event.aborted)
      const expressed = !round.endTurn && outcome.status === 'completed' && outcome.output?.trim() !== '[[PASS]]'
        ? outcome.output : undefined
      const silent = round.endTurn
      round.endTurn = false
      const issue = toolIssue(outcome.tools)
      if (issue) actionDone?.progress(issue)
      actionDone?.done(outcome.status, outcome.usage, outcome.error, outcome.output)
      actionDone = undefined
      const { entries: turn, users, references } = privateExperience(records, workers.results, round.linkPeers)
      if (!event.aborted && round.privatePsyche.length) {
        const proposals = round.privatePsyche.at(-1)?.planReviews
        if (Array.isArray(proposals) && proposals.length && users.length === round.privatePsyche.length) {
          if (!issue && (silent || outcome.status === 'completed')) {
            const branch = ctx.sessionManager.getBranch()
            const latest = branch.findLastIndex(e => e.type === 'message' && e.message.role === 'user')
            const quoted = proposals.filter(p => p?.evidence)
            if (quoted.length) await checkPlans(ctx, quoted, branch, false, expressed)
            if (!silent) await checkPlans(ctx, proposals.filter(p => !p?.evidence), branch.slice(latest + 1), true)
          }
        }
        await observePrivateTurn(state, users, round, outcome.tools.succeeded, error => report(ctx, error),
          expressed, outcome.tools.names, round.takeWork(outcome.tools.used, end))
      }
      const turnHistory = privateHistory
      privateHistory = []
      const completed = !!input && outcome.status === 'completed' && (bot.embedding || (cognitive && mindOf(bot.settings).people))
      foreground = undefined
      input = ''
      if (!cognitive) scheduleDaily(ctx)
      if (!completed || !turn.length) return
      const finish = async () => {
        if (cognitive && mindOf(bot.settings).people) {
          await commitPrivateContacts(call, users, round, error => report(ctx, error))
        }
        if (!bot.embedding) return
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        const extra = cognitive ? references() : undefined
        const work = finishMemory(sid, branch, await recentWindow(sid, branch, turnHistory), turn, extra)
        if (cognitive) return detach(ctx, work)
        if (await work) return
        // SOUL has its own UTC schedule, independent of the dialogue batch.
        if (bot.autoSoul) await collect([])
      }
      background = finish().catch(error => report(ctx, error)).finally(() => { background = undefined })
    })
    pi.on('session_shutdown', async () => {
      for (const cancel of waiting.values()) cancel()
      clearTimeout(timer)
      controller.abort()
      if (daily) await call({ action: 'pauseDaily' })
      await Promise.all([workers.close(), review, background, daily, waking])
      await Promise.all(pendingMemory)
    })
    runReflection = reflectNow
  }
  return { extension, pauseWork: () => round.pauseWork(), bindPrivateStream, perceptionMedia, splitReplies, replyPreview, group: (...args: Parameters<GroupCommand>) => group(...args), wake: (id: string, stop?: boolean) => wake(id, stop), compact: () => compact(), reflect: () => runReflection
    ? runReflection() : Promise.reject(new Error('智能体会话尚未就绪')), tools: botTools({
      call, social, planActivity, profile: () => bot,
      currentTurn: () => imageTurn.getStore(), channelTurn: () => channelTurn, plugin: plugins.tool,
      cognition: cognitive ? {
        recall: query => recall(query, round.sharedRecall ?? round.memories),
        request: task => round.tasks.push(task), relationships, sessions: workers.tool
      } : undefined
    }),
    async selection(runtime: ModelRuntime) {
      await register(runtime)
      const model = selectModel(runtime, conversationModel())
      const level = botThinkingLevel(bot.settings, 'action')
      return { model, thinkingLevel: level ? clampThinkingLevel(model, level) : cognitive ? getSupportedThinkingLevels(model)[0] : undefined }
    }
  }
}
