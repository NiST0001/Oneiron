import { ONEIRON_TOOLS } from '../../shared/capabilities'
import { AsyncLocalStorage } from 'node:async_hooks'
import { randomUUID } from 'node:crypto'
import { basename, dirname, join } from 'node:path'
import { createAssistantMessageEventStream, contentText, clampThinkingLevel, getSupportedThinkingLevels, type AssistantMessage, type Usage } from '@earendil-works/pi-ai'
import { defineTool, type SessionManager, type AgentSession, type ExtensionContext, type ExtensionFactory, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { botThinkingLevel, mindOf } from '../../shared/bots'
import type { Bot, BotChannel, BotRun, BotTurnEntry, Fact, PeopleUpdate } from '../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../atomic-json-file'
import { emptyUsage, type createSubagentRunner, type SubagentResult } from '../agent/subagents'
import { sessionMode } from '../agent/wire'
import { dailyDelay, localDay } from '../memory/maintenance'
import type { ChannelMemory, GroupTurn } from './groups'
import { groupContext } from './groups/context'
import { ReadyWindows, windowDecision, windowPayload, windowPerception, windowPlans, windowWaits, type RoomContext, type Ticket, type WindowInput, type WindowPlan } from './cognition/windows'
import { setImmediate as nextDispatch } from 'node:timers/promises'
import { routeMedia } from '../multimodal/input'
import { NativeMedia } from '../multimodal/runtime'
import { runGroupTurn } from './groups/runtime'
import { dialogueTime, localTime } from './time'
import { deliberate, perceptionNotes, thinkingNotes } from './cognition/deliberation'
import { groupActivity, type GroupCommand } from './groups/activity'
import { actionContext, botContext } from './context'
import { sharedWindow, type CurrentTopic, type WindowMessage } from './shared-window'
import type { GroupHistory } from '../../shared/bots'
import { trackExtraction } from './memory-history'
import { memoryBatch, type ExtractMemory } from './memory-batch'
import { actionEvidence } from './memory-evidence'
import { audience, sentReceipt, type Receipt } from './cognition/audience'
import { psychePrompt, type Psyche } from './cognition/psyche'
import { dialogueEntry } from './dialogue'
import { botStoragePaths } from './storage-layout'
import { PERCEPTION_FORMAT, thinkingFormat } from './prompts'
import { recentLinkPeers } from './cognition/people'
import { botState, structured, thoughtStatus } from './reflection'
import { managedSessions } from './workers'
import { registerLocalModels } from './local-models'
import { qqProvider } from '../../shared/desktop-protocol/bot-channels'
import { guestOperations } from './channels/onebot11/manage'
import { manageGuidance, manageTool } from './channels/manage-tool'
import { outreachGuidance, outreachTool } from './channels/outreach'
import { channelReadGuidance, channelReadTool } from './channels/read-tool'
import { pauseReply, replyGuidance, replyLines, replyPreview } from './channels/replies'
import { blockSenderTool, connectionTool, qqChatTool, replyImageTool } from './channels/tool'
import { remainingProposals, relationshipGuidance, relationshipTool, type RelationshipReceipt } from './cognition/relationship-tool'
import { avatarTool } from './avatar-tool'
import { groupGuidance, groupTool } from './groups/tool'
import { appendHistory, historyPage } from './operation-history'
import { wakeTime } from './wakeup'
import { wakeupGuidance, wakeupTool } from './wakeup-tool'
import { pluginDispatcher } from './plugins'
import { actionModel, selectModel, stagePrompts, stageRunner, trackRun } from './runtime/stages'
import { cognitiveExtraction } from './runtime/extraction'

export { trackRun, perceptionNotes }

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
  const splitReplies = new WeakSet<AssistantMessage>()
  let qqTurn: string | undefined
  const imageTurn = new AsyncLocalStorage<GroupTurn>()
  const oneBotTurn = () => {
    const turn = imageTurn.getStore()
    return turn?.channelProvider === 'onebot11' && turn.externalChannel ? turn.id : undefined
  }
  let wakeActive = false
  let wakePsyche: Psyche | undefined
  const wakeReceipts: Receipt[] = []
  const privatePsyche: (Psyche | undefined)[] = []
  const social: BotChannel = async (operation, signal) => {
    const turn = imageTurn.getStore()
    if (turn?.externalChannel && !turn.channelOwner && (operation.action === 'qqManage' || operation.action === 'napcat') &&
      operation.request.operation === 'accounts') return [{ provider: turn.channelProvider, appId: turn.channelAppId }]
    if (turn?.externalChannel && !turn.channelOwner && operation.action === 'qqManage' &&
      !Object.hasOwn(guestOperations, operation.request.operation)) {
      throw new Error('此操作仅供主人和内部会话使用')
    }
    if (turn?.externalChannel && !turn.channelOwner && operation.action === 'channelConnection') throw new Error('仅主人可操作消息渠道')
    if (wakeActive && (operation.action === 'channelConnection' || operation.action === 'qqManage' || operation.action === 'replyImage' || operation.action === 'qqChat' ||
      ((operation.action === 'group' || operation.action === 'napcat') && operation.request.operation === 'send'))) {
      const { wakeup } = await profile()
      if (!wakeup?.enabled) throw new Error('自主活动已关闭')
    }
    signal?.throwIfAborted()
    const result = await call(operation, signal)
    if (wakeActive && cognitive) {
      const receipt = sentReceipt(operation, result, bot.settings.qqOwners)
      if (receipt) wakeReceipts.push(receipt)
    }
    if (turn?.externalChannel && !turn.channelOwner && (operation.action === 'qqChat' || operation.action === 'replyImage') &&
      operation.request.operation === 'download' && operation.request.output) {
      return { ...result as object, path: basename(operation.request.output) }
    }
    return result
  }
  const cognitive = bot.settings.mode === 'cognition'
  let endPrivateTurn = false
  let privateToolsOnly = false
  // Pi has accepted the user message by agent_start. Finish its loop locally
  // without a provider request, tool calls, or a cancellation receipt.
  function bindPrivateStream(agent: Pick<AgentSession['agent'], 'streamFunction'>) {
    if (!cognitive) return
    const stream = agent.streamFunction
    agent.streamFunction = (model, context, options) => {
      if (!endPrivateTurn) return stream(model, context, options)
      const local = createAssistantMessageEventStream()
      const message: AssistantMessage & { oneironEndTurn: true } = { role: 'assistant', oneironEndTurn: true,
        api: model.api, provider: model.provider, model: model.id, timestamp: Date.now(), content: [], stopReason: 'stop', usage: emptyUsage() }
      if (options?.signal?.aborted) local.push({ type: 'error', reason: 'aborted', error: { ...message, stopReason: 'aborted' } })
      else local.push({ type: 'done', reason: 'stop', message })
      return local
    }
  }
  const canReview = () => cognitive && bot.settings.reflection && bot.embedding &&
    mindOf(bot.settings).memory
  const state = botState(paths.runtime, call)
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
  const tasks: string[] = [], memories: Fact[] = []
  let sharedRecall: Fact[] | undefined
  const fetchFacts = (query: string, signal?: AbortSignal) => call({ action: 'recall', query }, signal) as Promise<Fact[]>
  const recall = async (query: string, target = memories) => {
    const found = await fetchFacts(query)
    for (const item of found) if (!target.some(m => m.id === item.id)) target.push(item)
    return found
  }
  const search = defineTool({ name: ONEIRON_TOOLS.memorySearch, label: '查找心智记忆',
    prepareLoadout: () => !mindOf(bot.settings).memory ? { hiddenDeclarations: [ONEIRON_TOOLS.memorySearch] } : {},
    description: '查找与问题相关的长期记忆，返回内容、权重、置信度和记忆 ID。',
    parameters: Type.Object({ query: Type.String() }), async execute(_id, { query }) {
      const items = bot.embedding ? await recall(query, sharedRecall ?? memories) : []
      return { content: [{ type: 'text' as const, text: JSON.stringify(items) }], details: {} }
    } })
  let contacts: PeopleUpdate | undefined
  const earlierContacts: { update?: PeopleUpdate; linkPeers: string[] }[] = []
  let relationshipScope: { turn: string; peers?: string[]; linkPeers?: string[] }
  const relationships = relationshipTool(call, () => mindOf(bot.settings), async (id, update) => {
    const scope = relationshipScope
    const saved = await call({ action: 'people', update, source: { ...scope, turn: scope.turn + ':tool:' + id } }) as RelationshipReceipt
    if (scope === relationshipScope) {
      contacts = remainingProposals(contacts, saved)
      if (!scope.peers && !scope.turn.startsWith('wake:')) {
        for (const prior of earlierContacts) prior.update = remainingProposals(prior.update, saved)
      }
    }
    return saved
  })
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
    let source: ChannelMemory['source']
    let codingTools: string[] | undefined
    let actionDone: ReturnType<typeof start> | undefined
    let previousModel = conversationModel(), previousLevel = botThinkingLevel(bot.settings, 'action')

    const stages = stageRunner(call, models, runChild,
      () => ({ bot, foreground, signal: controller.signal, member, qqTurn, runtime: paths.runtime }), appendUsage)
    const { runStage, memberAction } = stages
    const usedTool = (entries: ReturnType<typeof turnEntries>) => entries.some(e =>
      e.type === 'message' && e.message.role === 'toolResult' && !e.message.isError)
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
    const batch = memoryBatch(file('memory-batch'), cognitive, () => !bot.settings.qqIndependentContext)
    const groupHistory = async (except?: string) =>
      (await call({ action: 'recentGroups', except }) ?? []) as GroupHistory[]
    const recentWindow = async (sid: string, branch: ReturnType<typeof turnEntries>, history: GroupHistory[],
      incoming?: WindowMessage, current?: CurrentTopic) =>
      sharedWindow(branch, await batch.start(sid, branch), await batch.afterTime(sid), bot.settings,
        history, bot.botId, incoming, current)
    let privateHistory: GroupHistory[] = []
    let privateLinkPeers: string[] = []
    const automatic = () => bot.embedding && (cognitive ? bot.settings.autoMemory !== false : bot.settings.memoryProfile.model)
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
        wakeActive, automatic: !!automatic(),
        request: requested ? { tasks: tasks.slice(), source, memories: memories.slice() } : undefined
      })
      return trackExtraction(paths.runtime, model, extract, warn)
    }
    function finishMemory(sid: string, branch: ReturnType<typeof turnEntries>,
      window: Pick<ReturnType<typeof sharedWindow>, 'first' | 'keys'>, turn: BotTurnEntry[], extra?: Parameters<typeof batch>[8]) {
      const requested = cognitive && tasks.length > 0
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

    async function routeGroupMedia(context: RoomContext, signal: AbortSignal) {
      const speech = process.env.ONEIRON_SPEECH_SETTINGS_FILE
      if (context.images.length && speech) {
        const reading = context.room.reading
        const media = await routeMedia(dirname(speech), { text: reading ? '' : context.user.text, images: context.images },
          perceptionMedia?.model() ?? selectModel(models(), actionModel(bot)), session().extensionRunner!.createCommandContext().modelRegistry, signal, record => appendUsage(record),
          perceptionMedia?.decisionVision())
        if (reading) reading.mediaNotes = media.text || undefined
        else context.user.text = context.recent[context.currentIndex]!.text = media.text
        const sources = context.room.imageSources!
        context.room.imageSources = media.imageSources.length ? media.imageSources.map(index => sources[index]!) : undefined
        context.room.nativeSources = media.nativeSources.length ? media.nativeSources.map(index => sources[index]!) : undefined
        context.images = media.images
        context.pictures = media.pictures
        return media.native
      }
    }

    async function readWindow(ticket: Ticket): Promise<WindowInput> {
      const { signal } = ticket.controller
      const context = await groupContext(ticket.turn, true, signal)
      signal.throwIfAborted()
      const native = await routeGroupMedia(context, signal)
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

    async function think(user: string, recentDialogue: unknown[], options: Omit<WindowInput, 'user' | 'recentDialogue'> & { ticket?: Ticket } = {}) {
      const { images, room, native, priorDecision, ticket, pictures = images } = options
      const reading = room?.reading
      const { get, mind, prompt } = stagePrompts(bot, modelMemory())
      const reusable = ticket && !isolatedChannel(ticket.turn) ? ticket.prepared : undefined
      const others = wakeActive || reusable || (ticket && isolatedChannel(ticket.turn)) ? []
        : await inbox.collect(readWindow, !!bot.settings.qqIndependentContext, foreground ?? controller.signal)
      const replaced = new Set(others.flatMap(({ ticket: { turn } }) =>
        !turn.externalChannel || turn.channelRoom ? [turn.group.id] : []))
      const history = replaced.size ? recentDialogue.filter(line =>
        !(line && typeof line === 'object' && 'groupId' in line && typeof line.groupId === 'string' && replaced.has(line.groupId))) : recentDialogue
      const inputs: WindowInput[] = [{ user: reading ? undefined : user, recentDialogue: history, images, pictures, room, native, priorDecision },
        ...others.map(row => row.input)]
      const vision = inputs.some(i => (i.pictures ?? i.images)?.length) && perceptionMedia!.decisionVision()
      const combined = others.length ? windowPayload(inputs, vision) : undefined
      const perceptionImages = combined?.images ?? images
      const decisionImages = vision ? combined?.pictures ?? pictures : undefined
      // Joint search results belong only to perception and deliberation. Each
      // extraction keeps its own recalls, original turn and decision.
      const facts = combined ? [...new Map([...memories, ...others.flatMap(row => row.ticket.memories ?? [])]
        .map(fact => [fact.id, fact])).values()] : memories
      const query = [user, room?.speaker?.id, room?.speaker?.name, ...(room?.roster.map(m => m.name) ?? []),
        ...others.map(row => JSON.stringify(row.input.recentDialogue))].filter(Boolean).join('\n')
      const context = await state.context(query)
      const { social, character, strategy } = context
      const searches = [query]
      let directory = context.contacts
      const observed = {
        currentTime: '',
        ...(combined ? {} : {
          recentDialogue: dialogueTime(recentDialogue), priorDecision, ...(reading ? {} : wakeActive ? { wakeIntent: user } : { user })
        }),
        ...(social.length && { social }),
        ...(bot.embedding && { memorySearchResults: facts })
      }
      const format = get('understanding')?.outputSchema?.trim()
      const outputFormat = [combined && windowPerception, format || PERCEPTION_FORMAT,
        priorDecision !== undefined && '本轮收到追加消息。对照 priorDecision，明确最新要求、纠正或撤销。旧方案只代表计划。',
        wakeActive && 'wakeIntent 是自主计划，区分自身目标和用户要求。',
        room && '保留发言人姓名、完整身份编号、诉求和引用归属。source 标明其他会话，user 是本机用户，self 是自己。',
        format && bot.embedding && '选中记忆的编号列入 memoryIds。',
        reading && !combined && '按 id 区分同名者。保留 inBatch 的消息序号 seq、点名和附件归属。replyTarget 仅标明投递触发消息。media 为原附件编号，imageSources 和 nativeSources 分别按画面与原生附件顺序列出原附件、发言序号与身份。转换内容见 mediaNotes。还需等补充时仅返回 {"waitSeconds":正整数秒数}。'
      ].filter(Boolean).join(' ')
      const identity = {
        name: bot.name, codingProjects: bot.projects, persona: mind.personality ? bot.settings.persona : undefined,
        ...(character.length && { character })
      }
      const schema = get('decision')?.outputSchema?.trim()
      const channelRequest = (room?.speaker || reading) && bot.embedding && modelMemory()
      const track = mind.memory && !reusable
      const psyche = track && !wakeActive ? await state.outlook([ticket, ...others.map(row => row.ticket)]
        .map(t => audience(t?.turn, bot.settings.qqOwners))).catch(error => {
          console.warn('读取心理状态失败', error)
          return undefined
        }) : undefined
      const decisionFormat = [track && !schema && psychePrompt, combined && windowDecision, schema || thinkingFormat(mind, !!combined),
        perceptionImages?.length && '普通回查省去图片。需要感知复核画面时，在 perceptionRequest 同级加 "reviewImages":true。',
        priorDecision !== undefined && '根据追加消息修订方案，以最新要求为准，已执行事项由行动核对工具回执，避免重复执行。',
        wakeActive && '优先履行已安排的事项。结合兴趣、共同经历和近况，判断是否探索新问题、阅读获准群聊或维护联系。兴趣是倾向，疲劳高时减少额外活动与后续排期。',
        wakeActive && mind.people && '结合已有约定、对方近况和交流边界，判断是否适合跟进、关心或修复误会。计划联系与实际互动分开记录。',
        (combined || room) && mind.people && '沿用发言人的完整身份编号，区分本人和转述。',
        (channelRequest || (combined && bot.embedding && modelMemory())) && '外部渠道可用 memoryRequest 申请本轮记忆提炼。',
        (reading || combined?.targets.some(t => t.targets)) && '回复时给 replySeq（首条引用序号，全群填 null），多人分别在步骤中注明序号。'
      ].filter(Boolean).join(' ')
      const drive = wakeActive && mind.memory ? await thoughtStatus(paths.runtime)
        .catch(error => { console.warn('读取自发思维状态失败', error); return undefined }) : undefined
      let botState = mind.mood ? await state.emotion() : undefined
      const waits = new Map<number, number>()
      let plans: WindowPlan[] = []
      let seconds = reusable?.seconds ?? false
      const runDecision = () => deliberate(foreground ?? controller.signal, async (question, prior, selectedIds, includeImages) => {
        if (question === 'localTimeSeconds') {
          seconds = true
          observed.currentTime = localTime(new Date(), true)
          const output = '本机时间：' + observed.currentTime
          return { output, notes: output, selected: [], discard: [], waitSeconds: undefined }
        }
        if (question && mind.people) {
          searches.push(question)
          directory = (await state.context(searches.join('\n'))).contacts
        }
        foreground?.throwIfAborted()
        const observedAt = new Date()
        observed.currentTime = localTime(observedAt, seconds)
        const showImages = includeImages && !!perceptionImages?.length
        const windows = combined && (showImages ? combined.windows : combined.windows.map(w => ({
          ...w, imageIds: undefined, room: w.room && { ...w.room, imageSources: undefined }
        })))
        return runStage('understanding', prompt('understanding'), {
          ...observed, windows, room: !combined && room ? { name: room.name, announcement: room.announcement,
            roster: room.roster, speaker: room.speaker, reading, nativeSources: room.nativeSources,
            imageSources: showImages ? room.imageSources : undefined } : undefined,
          outputFormat, ...(mind.people && directory && { contacts: directory }),
          ...(question && { perceptionRequest: question, prior, selectedIds }),
          ...(question && combined && { priorWaits: Array.from(waits, ([window, waitSeconds]) => ({ window, waitSeconds })) })
        }, text => {
          if (combined) windowWaits(text, inputs, waits)
          return perceptionNotes(text, observedAt, facts, !!format, !!reading && !combined, seconds)
        }, showImages ? perceptionImages : undefined, undefined, combined?.native ?? native)
      }, (understanding, selected) => runStage('decision', prompt('decision', !!combined), {
        ...identity, instructions: bot.instructions, rules: bot.rule, botState,
        psyche, ...(drive && { affect: drive.affect, interests: drive.interests, fatigue: drive.fatigue,
          options: drive.options, activeThought: drive.urges.find(item => item.scheduled === currentWake), responses: drive.responses }), currentTime: observed.currentTime,
        understanding, ...(selected.length && { memorySearchResults: selected }),
        ...(mind.people && directory && { contacts: directory }),
        ...(strategy.length && { strategy }), outputFormat: decisionFormat,
        room: !combined && room ? { name: room.name, instruction: room.instruction, roster: room.roster, speaker: room.speaker,
          imageSources: decisionImages?.length ? room.imageSources : undefined } : undefined,
        targets: combined ? undefined : reading?.targets, windows: combined?.targets.map(target =>
          ({ ...target, waitSeconds: waits.get(target.window) }))
      }, text => {
        const single = thinkingNotes(text, !!schema)
        if (!combined || single.question) return single
        plans = windowPlans(text, inputs.length, !!schema, waits)
        return { output: plans.map((p, i) => '窗口 ' + (i + 1) + '：' + (p.formatError || p.output)).join('\n'),
          formatError: plans.find(p => p.formatError)?.formatError }
      }, decisionImages))
      if (combined) sharedRecall = facts
      const result = reusable ? { plan: reusable, understanding: '', output: '' }
        : await runDecision().finally(() => { sharedRecall = undefined })
      if (!result.plan) return { waitSeconds: result.waitSeconds }
      const plan: WindowPlan = plans[0] ?? result.plan
      if (combined) {
        for (const [i, row] of others.entries()) {
          const part = plans[i + 1]!
          if (part.formatError) row.ticket.error = part.formatError
          else row.ticket.prepared = { ...part, seconds }
        }
      }
      if (combined && plan.formatError) throw new Error(plan.formatError)
      if (plan.waitSeconds) return { waitSeconds: plan.waitSeconds }
      if (channelRequest && typeof plan.memoryRequest === 'string' && plan.memoryRequest.trim()) tasks.push(plan.memoryRequest.trim())
      if (mind.memory) {
        const change = plan.psyche as Psyche | undefined
        if (wakeActive) wakePsyche = change
        else if (ticket) {
          ticket.controller.signal.throwIfAborted()
          await state.observe('chat', change, audience(ticket.turn, bot.settings.qqOwners))
        } else privatePsyche.push(change)
      }
      if (mind.people) contacts = plan.contacts
      if (mind.mood && plan.mood) botState = await state.saveMood(plan.mood)
      source = { decision: plan.output, ...(!combined && !reusable && { understanding: result.understanding }) }
      if (!reusable) await writeAtomicJson(file('cognition'), { understanding: result.output, decision: result.plan.output,
        time: Date.now(), recalled: facts.map(({ id, revision }) => ({ id, revision })) })
      if (plan.endTurn) return { endTurn: true } as const
      return { ...identity, botState, currentTime: localTime(new Date(), seconds), decision: plan.output, ...(plan.toolsOnly && { toolsOnly: true }), outputFormat: get('action')?.outputSchema,
        ...(reading && { targets: reading.targets, replySeq: plan.replySeq }) }
    }

    // Wakeups and group replies both use the active member's tools and model
    // in an in-memory conversation, with a single usage and activity receipt.
    const inbox = new ReadyWindows()
    const isolatedChannel = (turn: GroupTurn) => !!turn.externalChannel &&
      (!turn.channelOwner || !!bot.settings.qqIndependentContext || (!turn.channelRoom && !qqProvider(turn.channelProvider)))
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
        memories.length = tasks.length = 0
        source = contacts = undefined
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        let window: Pick<ReturnType<typeof sharedWindow>, 'first' | 'keys'>
        const isolated = turn.delivery?.memory.independent ?? isolatedChannel(turn)
        if (isolated) ticket.context = undefined
        const localWindow = () => ({ first: 0, keys: turn.messages.map(m => `group:${turn.group.id}:${m.seq}`) })
        if (turn.delivery) {
          const { memory, sent } = turn.delivery
          if (!bot.embedding) return { text: '' }
          const entries = [memory.input]
          if (sent) entries.push({ id: turn.id, parentId: memory.input.id, role: 'assistant', text: turn.delivery.attributed ?? sent })
          window = memory.window ?? (isolated ? localWindow() : await recentWindow(sid, branch, await groupHistory()))
          if (modelMemory()) {
            tasks.push(...memory.tasks)
            source = memory.source
            if (memory.memories) memories.push(...memory.memories)
          }
          signal.throwIfAborted()
          await finishMemory(sid, branch, window, entries, {
            evidence: memory.evidence, channel: turn.externalChannel, scope: isolated ? turn.group.id : undefined,
            shared: !isolated && !bot.settings.qqIndependentContext, continuation: memory.continuation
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
            if (!ticket.context) native = await routeGroupMedia(context, signal)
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
              memories.length = 0
            }
            return shared.recent
          },
          async prepare({ query, recent, room, images, pictures }) {
            if (ticket.context && ticket.memories) memories.push(...ticket.memories)
            else if (bot.embedding && query) await recall(query)
            if (!cognitive) return { details: { currentTime: localTime(), projects: bot.projects, memories } }
            const result = await think(query, recent, { images, room, native, ticket, pictures })
            if ('waitSeconds' in result) return { details: {}, waitSeconds: result.waitSeconds }
            if (result.endTurn) return { details: {}, endTurn: true, contacts }
            relationshipScope = { turn: turn.id, peers: room.roster.filter(m => m.id !== 'self').map(m => m.id),
              linkPeers: recentLinkPeers(recent) }
            return { details: result, get contacts() { return contacts }, prompt: stagePrompts(bot, modelMemory()).prompt('action') }
          },
          async respond(label, instruction, payload, project, images) {
            const prompt = [bot.instructions, bot.rule, bot.soul, instruction].filter(Boolean).join('\n')
            if (turn.externalChannel && qqProvider(turn.channelProvider)) qqTurn = turn.id
            const run = () => memberAction('group', label, plugins, prompt, payload, signal, project, images, turn.externalChannel ? turn : undefined, cognitive ? undefined : native)
            const { reply, text, workerSession } = await imageTurn.run(turn, run)
            action = workerSession
            if (reply.status !== 'completed') throw new Error(reply.text)
            if (cognitive && mindOf(bot.settings).memory && usedTool(workerSession.getBranch())) await state.observe('tool')
            return text
          },
          async remember(entries, multiple) {
            if (!bot.embedding) return
            const evidence = (cognitive || turn.reading) && action ? actionEvidence(entries[0]!.id, action.getBranch()) : undefined
            const items = turn.externalChannel ? evidence?.filter(item => item.kind !== 'image') : evidence
            if ((turn.externalChannel || multiple) && entries.length > 1) {
              channelMemory = { independent: !!isolated, window: { first: window.first, keys: window.keys },
                input: entries[0]!, evidence: items, tasks: tasks.slice(),
                ...(tasks.length && { source, memories: memories.slice() }) }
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
        qqTurn = undefined
        member = undefined
        foreground = undefined
        memories.length = tasks.length = 0
        waking = undefined
        if (controller === active) controller = new AbortController()
      }
    }

    let currentWake: string | undefined
    wake = async (id, stop) => {
      if (stop) {
        if (id === currentWake) controller.abort()
        return ''
      }
      const ctx = session().extensionRunner?.createCommandContext()
      if (!ctx || !ctx.isIdle() || foreground || waking || review || background || daily) return 'busy'
      const active = controller, { signal } = active
      let record: { started: number; intent: string; scheduled: number; summary?: string; message?: string; error?: string } | undefined
      let rested = false
      const run = async () => {
        const current = await profile()
        if (!current.wakeup?.enabled) return 'disabled'
        if (!ctx.isIdle() || active !== controller || signal.aborted || daily) return 'busy'
        const plan = await call({ action: 'wake.claim', id }) as { intent: string; at: number } | null
        if (!plan) return 'retired'
        record = { started: Date.now(), intent: plan.intent, scheduled: plan.at }
        signal.throwIfAborted()
        bot = current
        foreground = signal
        memories.length = tasks.length = 0
        source = contacts = undefined
        await register(models())
        applyCodingTools(ctx)
        const workerPlugins = await preparePlugins()
        const branch = ctx.sessionManager.getBranch()
        const { recent } = await recentWindow(ctx.sessionManager.getSessionId(), branch, await groupHistory())
        let previous: Record<string, unknown> | undefined
        try { previous = historyPage(paths.runtime, 'wakeup', 0, 1).items[0] }
        catch (error) { console.warn('读取上次唤醒记录失败', error) }
        const intent = [plan.intent, previous?.summary && '上次唤醒记录：' + previous.summary].filter(Boolean).join('\n')
        if (bot.embedding) await recall([intent, bot.instructions, bot.soul].filter(Boolean).join('\n'))
        signal.throwIfAborted()
        relationshipScope = { turn: 'wake:' + id, linkPeers: recentLinkPeers(recent) }
        const details = cognitive ? await think(intent, recent)
          : { memories, intent: plan.intent, previous, now: localTime(), projects: bot.projects, recentDialogue: dialogueTime(recent) }
        signal.throwIfAborted()
        const key = 'wake:' + id
        const saveContacts = async () => {
          if (cognitive && contacts && mindOf(bot.settings).people) {
            const linkPeers = recentLinkPeers(recent)
            await call({ action: 'people', update: contacts, source: { turn: key, ...(linkPeers.length && { linkPeers }) } }).catch(error => report(ctx, error))
          }
        }
        if ('endTurn' in details && details.endTurn) {
          rested = true
          record.summary = '思考后主动结束本轮'
          await saveContacts()
          return 'completed'
        }
        const canPlan = pi.getActiveTools().includes(ONEIRON_TOOLS.wakeup)
        const outputFormat = '仅返回 JSON，summary 必填且非空：{"summary":"实际结果与后续安排","message":"想主动告诉用户的话"}，无话想说时省略 message。'
        const prompt = [bot.instructions, bot.rule, bot.soul, cognitive && stagePrompts(bot, modelMemory()).prompt('action'),
          cognitive ? '这是自主唤醒，按方案执行授权范围内的工作。' : '这是定时唤醒。按 intent 核对现状并执行授权范围内的后续工作。上次活动和近期对话仅作背景。',
          canPlan && wakeupGuidance,
          pi.getActiveTools().includes(ONEIRON_TOOLS.relationship) && relationshipGuidance,
          pi.getActiveTools().includes(ONEIRON_TOOLS.group) && groupGuidance,
          pi.getActiveTools().includes(ONEIRON_TOOLS.channelRead) && channelReadGuidance,
          pi.getActiveTools().includes(ONEIRON_TOOLS.qqManage) && manageGuidance,
          pi.getActiveTools().includes(ONEIRON_TOOLS.outreach) && outreachGuidance,
          outputFormat].filter(Boolean).join('\n')
        if (cognitive) await workers.beginTurn()
        signal.throwIfAborted()
        signal.addEventListener('abort', workers.abort, { once: true })
        const { reply, text, workerSession } = await memberAction('wakeup', plan.intent, workerPlugins, prompt, {
          ...details, outputFormat
        }, signal, raw => {
          const result = structured<{ message?: string; summary?: string }>(raw)
          if (typeof result?.summary !== 'string' || !result.summary.trim() ||
            (result.message !== undefined && typeof result.message !== 'string')) return
          record!.summary = result.summary.trim()
          return result.message?.trim() ?? ''
        }).finally(() => {
          signal.removeEventListener('abort', workers.abort)
          return cognitive ? workers.close() : undefined
        })
        signal.throwIfAborted()
        if (reply.status !== 'completed') {
          record.error = reply.text
          return reply.status
        }
        const latest = await profile()
        signal.throwIfAborted()
        if (!latest.wakeup?.enabled) return 'aborted'
        let entryId: string | undefined
        if (cognitive && mindOf(latest.settings).memory && usedTool(workerSession.getBranch())) await state.observe('tool')
        signal.throwIfAborted()
        if (text && !reply.answeredBy) {
          record.error = '缺少唤醒消息的模型信息，消息未发送。'
          return 'failed'
        }
        if (text && reply.answeredBy) {
          entryId = publish(text, reply.answeredBy, 'oneiron-bot-wakeup')
          if (entryId) wakeReceipts.push({ id: entryId, person: 'user', text, at: Date.now() })
          record.message = text
        }
        await saveContacts()
        // Keep wake evidence independent of private/group turn counters and user messages.
        if (latest.embedding && (automatic() || tasks.length) && !signal.aborted) {
          const requested = tasks.length > 0
          const extract = extractor(requested)
          if (cognitive) {
            const evidence = actionEvidence(key, workerSession.getBranch(), workers.results)
            const content = JSON.stringify({ wakeIntent: plan.intent, summary: record.summary, message: record.message })
            detach(ctx, batch.queue(async () => {
              await extract([{ id: key, parentId: null, role: 'assistant', text: content }], requested, evidence, 'wake')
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
      wakePsyche = undefined
      wakeReceipts.length = 0
      currentWake = id
      wakeActive = true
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
            try { appendHistory(paths.runtime, 'wakeup', Date.now(), { ...record, planId: id, status, model: actionModel(bot) }) }
            catch (error) { console.warn('记录唤醒历史失败', error) }
            if (cognitive && mindOf(bot.settings).memory) {
              await state.observe(rested ? 'rest' : 'wake', status === 'completed' ? wakePsyche : undefined, [], wakeReceipts, { id, status })
                .catch(error => console.warn('更新自主活动状态失败', error))
            }
          }
        }
      })()
      try { return await waking } finally {
        currentWake = undefined
        if (controller === active) controller = new AbortController()
        wakeActive = false
        waking = undefined
        foreground = undefined
        memories.length = tasks.length = 0
        source = contacts = undefined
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
        if (!canReview()) return '当前未开启自发思维或缺少嵌入模型'
        if (!ctx.isIdle() || review || background || pendingMemory.size || daily) return '当前会话不空闲，跳过本次自发思维'
        await register(models())
        if (waking || foreground || active !== controller) return '当前会话不空闲，跳过本次自发思维'
        const branch = ctx.sessionManager.getBranch()
        const lastUser = branch.findLast(e => e.type === 'message' && e.message.role === 'user')
        const idle = () => ctx.isIdle() && !active.signal.aborted && active === controller && !foreground && !waking
        const mayAct = (current: Bot) => current.settings.reflection === 'proactive' &&
          current.settings.thoughts?.initiative !== 0 && !!current.embedding && mindOf(current.settings).memory && idle()
        const canPlan = (current: Bot) => current.wakeup?.enabled &&
          !current.settings.disabledCapabilities?.includes(`tool:${ONEIRON_TOOLS.wakeup}`) &&
          pi.getActiveTools().includes(ONEIRON_TOOLS.wakeup)
        const work = state.review(stages.stage, bot.settings.reflection === 'proactive', async text => {
          const latest = await profile()
          const now = Date.now()
          if (!mayAct(latest) || (latest.wakeup?.enabled && wakeTime(now, latest.wakeup) > now)) return false
          // The private action already reported its usage. Publish only its final
          // words in the permanent SDK branch, then notify the mounted reader.
          return publish(text, stages.answeredBy!, 'oneiron-bot-reflection')
        }, idle, mindOf(bot.settings), bot.settings.persona, bot.settings.thoughts,
          lastUser ? Date.parse(lastUser.timestamp) : undefined, canPlan(bot) ? {
            plans: bot.wakeup?.plans?.map(p => p.intent) ?? [], ids: bot.wakeup?.plans?.map(p => p.id),
            schedule: async plan => {
              const latest = await profile()
              if (!mayAct(latest) || !canPlan(latest) || latest.wakeup?.plans?.some(p => p.intent === plan.intent)) return false
              const result = await call({ action: 'wakeup', edit: { operation: 'schedule', ...plan } }) as Bot['wakeup']
              return result?.plans?.find(p => p.intent === plan.intent)?.id ?? true
            }
          } : undefined)
        const outcome = work.then(() => '自发思维完成')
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
        if (cognitive && !mindOf(bot.settings).memory) return '请先开启长期记忆。'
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
    const plans: string[] = []
    function beginAction() {
      const actual = session().model ?? previousModel
      actionDone = start({ role: 'action', model: { provider: actual.provider, id: actual.id }, thinkingLevel: session().thinkingLevel })
    }
    let firstUser = true
    pi.on('message_start', async ({ message }, ctx) => {
      if (!cognitive || !input || message.role !== 'user') return
      if (firstUser) { firstUser = false; return }
      try {
        const media = perceptionMedia!.store.take(contentText(message.content, ''))
        const images = typeof message.content === 'string' ? undefined : message.content.filter(part => part.type === 'image')
        const window = await recentWindow(ctx.sessionManager.getSessionId(), ctx.sessionManager.getBranch(), privateHistory, message)
        earlierContacts.push({ update: contacts, linkPeers: privateLinkPeers })
        privateLinkPeers = recentLinkPeers(window.recent)
        if (bot.embedding && media.text) await recall(media.text)
        relationshipScope = { turn: randomUUID(), linkPeers: privateLinkPeers }
        const revised = await think(media.text, window.recent, { images, native: media.files, pictures: media.pictures,
          priorDecision: source?.decision ?? '' })
        endPrivateTurn = revised.endTurn === true
        privateToolsOnly = 'toolsOnly' in revised && revised.toolsOnly === true
        if (!endPrivateTurn && !actionDone) beginAction()
        input = JSON.stringify({ ...revised, amendment: '以这份修订方案为准，核对已有工具回执后继续。' })
        plans.push(input)
      } catch (error) { ctx.abort(); await report(ctx, error); throw error }
    })
    pi.on('context', event => {
      if (cognitive && input) return { messages: actionContext(event.messages, plans) }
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
      tasks.length = memories.length = 0
      source = undefined
      contacts = undefined
      privateLinkPeers = []
      firstUser = true
      endPrivateTurn = false
      privatePsyche.length = plans.length = earlierContacts.length = 0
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
        const { prompt } = stagePrompts(bot, modelMemory())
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
          const media = perceptionMedia?.store.take(event.prompt)
          const text = media?.text ?? event.prompt
          if (bot.embedding && text) await recall(text)
          if (!cognitive) {
            beginAction()
            input = JSON.stringify({ currentTime: localTime(), rules: bot.rule, soul: bot.soul, projects: bot.projects, memories, ...shared })
            return
          }
          if (mindOf(bot.settings).network) privateLinkPeers = recentLinkPeers(window.recent)
          relationshipScope = { turn: randomUUID(), linkPeers: privateLinkPeers }
          const decision = await think(text, window.recent, { images: event.images, native: media?.files, pictures: media?.pictures })
          endPrivateTurn = decision.endTurn === true
          privateToolsOnly = 'toolsOnly' in decision && decision.toolsOnly === true
          input = JSON.stringify(decision)
          plans.push(input)
          if (!endPrivateTurn) beginAction()
        }
        const active = pi.getActiveTools()
        const hints = [replyGuidance, active.includes(ONEIRON_TOOLS.relationship) && relationshipGuidance, bot.wakeup?.enabled && active.includes(ONEIRON_TOOLS.wakeup) && wakeupGuidance,
          active.includes(ONEIRON_TOOLS.group) && groupGuidance,
          active.includes(ONEIRON_TOOLS.channelRead) && channelReadGuidance,
          active.includes(ONEIRON_TOOLS.qqManage) && manageGuidance,
          active.includes(ONEIRON_TOOLS.outreach) && outreachGuidance].filter(Boolean).map(text => '\n' + text).join('')
        if (!cognitive) return { systemPrompt: `${event.systemPrompt}\n${bot.instructions}\n个人工具箱：${join(paths.files, 'tools')}${hints}` }
        return { systemPrompt: [bot.instructions, bot.rule, prompt('action')].filter(Boolean).join('\n') + hints }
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
      try {
        for (const line of tail) {
          if (line.pause) await pauseReply(line.pause, signal)
          if (signal.aborted) break
          publish(line.text, { api, model, provider }, 'oneiron-bot-reply')
        }
      } catch (error) { if (!signal.aborted) await report(ctx, error) }
    })
    pi.on('tool_execution_start', event => { actionDone?.progress(`正在调用 ${event.toolName}`) })
    pi.on('agent_settled', async (event, ctx) => {
      await workers.close()
      const ended = endPrivateTurn
      endPrivateTurn = false
      const records = actionDone || ended ? turnEntries(ctx, priorLeaf) : []
      const replies = records.flatMap(e =>
        e.type === 'message' && e.message.role === 'assistant' ? [e.message] : [])
      const answer = replies.findLast(m => !splitReplies.has(m))
      if (actionDone) {
        const output = answer && replies.slice(replies.lastIndexOf(answer)).map(m => contentText(m.content, '')).join('\n')
        const missing = cognitive && !ended && !event.aborted && answer?.stopReason === 'stop' && !output?.trim() &&
          !(privateToolsOnly && records.slice(records.findLastIndex(e => e.type === 'message' && e.message.role === 'user') + 1)
            .some(e => e.type === 'message' && e.message.role === 'toolResult' && !e.message.isError))
        actionDone.done(event.aborted || answer?.stopReason === 'aborted' ? 'aborted' : answer?.stopReason === 'stop' && !missing ? 'completed' : 'failed',
          replies.map(m => m.usage), answer?.errorMessage ?? (answer?.stopReason === 'length' ? '达到输出长度上限' : missing ? '行动没有返回回复正文' : undefined),
          output)
        actionDone = undefined
      }
      if (!event.aborted && privatePsyche.length) {
        const users = dialogue(records).filter(m => m.role === 'user')
        for (const [i, row] of users.entries()) {
          await state.observe('chat', privatePsyche[i], [{ person: 'user', replyId: row.id, at: row.time }])
            .catch(error => report(ctx, error))
        }
        if (usedTool(records)) {
          await state.observe('tool').catch(error => report(ctx, error))
        }
      }
      const turnHistory = privateHistory
      privateHistory = []
      const completed = !!input && !event.aborted && (bot.embedding || (cognitive && mindOf(bot.settings).people))
      foreground = undefined
      input = ''
      if (!cognitive) scheduleDaily(ctx)
      if (!completed || answer?.stopReason !== 'stop') return
      const history = dialogue(records), user = history.findIndex(m => m.role === 'user')
      if (user < 0) return
      const turn = history.slice(user)
      const linkPeers = privateLinkPeers
      const finish = async () => {
        if (cognitive && mindOf(bot.settings).people) {
          const updates = [...earlierContacts, { update: contacts, linkPeers }]
          for (const [i, entry] of turn.filter(m => m.role === 'user').entries()) {
            const observation = updates[i]
            if (!observation) continue
            const { update = {}, linkPeers } = observation
            await call({ action: 'people', update, source: { turn: entry.id, ...(linkPeers.length && { linkPeers }) } }).catch(error => report(ctx, error))
          }
        }
        if (!bot.embedding) return
        const branch = ctx.sessionManager.getBranch()
        const sid = ctx.sessionManager.getSessionId()
        const extra = cognitive ? { ids: records.slice(records.findIndex(e => e.id === turn[0]!.id))
          .filter(e => e.type === 'message').map(e => e.id), workers: workers.results.slice(), linkPeers } : undefined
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
  return { extension, bindPrivateStream, perceptionMedia, splitReplies, replyPreview, group: (...args: Parameters<GroupCommand>) => group(...args), wake: (id: string, stop?: boolean) => wake(id, stop), compact: () => compact(), reflect: () => runReflection
    ? runReflection() : Promise.reject(new Error('智能体会话尚未就绪')), tools: [groupTool(social, () => {
      const turn = imageTurn.getStore()
      return turn?.externalChannel ? undefined : turn
    }), replyImageTool(social, oneBotTurn), qqChatTool(social, oneBotTurn), channelReadTool(call), outreachTool(social), manageTool(social, () => {
      const turn = imageTurn.getStore()
      return !!turn?.externalChannel && !turn.channelOwner
    }), connectionTool(social, () => qqTurn), blockSenderTool(call, () => qqTurn), avatarTool(call), wakeupTool(call, () => !!bot.wakeup?.enabled), plugins.tool, ...(cognitive ? [search, memoryTool, relationships, workers.tool] : [])],
    async selection(runtime: ModelRuntime) {
      await register(runtime)
      const model = selectModel(runtime, conversationModel())
      const level = botThinkingLevel(bot.settings, 'action')
      return { model, thinkingLevel: level ? clampThinkingLevel(model, level) : cognitive ? getSupportedThinkingLevels(model)[0] : undefined }
    }
  }
}
