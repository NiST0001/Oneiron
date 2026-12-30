import { clampThinkingLevel, getSupportedThinkingLevels, type ImageContent } from '@earendil-works/pi-ai'
import { SessionManager, type ExtensionAPI, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { botThinkingLevel, mindOf, type Bot, type BotChannel, type BotModel, type Stage } from '../../../shared/bots'
import { memoryPolicy } from '../feedback/memory-policy'
import type { SubagentResult } from '../../agent/subagents'
import { childExecution, trackRun, type ChildRunner, type StartRun } from './execution'
import { channelReplyLines, groupReplyLines, replyLines } from '../channels/replies'
import { guestDirectory, guestInput } from '../channels/guest'
import type { GroupTurn } from '../groups'
import type { groupActivity } from '../groups/activity'
import type { evidenceReader } from '../feedback/memory-evidence'
import { beforeTools, replyError, toolIssue, toolOnlyComplete, toolReceipts } from '../feedback/outcome'
import { responsibilities } from '../prompts'

export { trackRun }

export function actionModel(bot: Bot) {
  return bot.settings.models.action ?? bot.model
}

export function selectModel(runtime: ModelRuntime, { provider, id }: BotModel) {
  const model = runtime.getModel(provider, id)
  if (!model) throw new Error(`找不到模型 ${provider}/${id}`)
  return model
}

export function actionPrompt(bot: Bot, scene: 'private' | 'group' | 'wakeup', ...parts: (string | false)[]) {
  return [bot.instructions, bot.rule, scene !== 'private' && bot.soul, ...parts].filter(Boolean).join('\n')
}

export function stagePrompts(bot: Bot) {
  const { canRequest } = memoryPolicy(bot)
  const custom = bot.settings.customStages
  const get = (role: Stage) => {
    const stage = custom.enabled ? custom.stages[role] : undefined
    return stage?.prompt.trim() || stage?.outputSchema?.trim() ? stage : undefined
  }
  const mind = mindOf(bot.settings)
  const prompt = (role: Stage, grouped = false) => {
    const extra = get(role)?.prompt.trim()
    const base = responsibilities(role, mind, canRequest, grouped)
    return extra ? `${extra}\n${base}` : base
  }
  return { get, mind, prompt }
}

type Member = ReturnType<typeof groupActivity> | undefined
type UsageRecord = Parameters<ExtensionAPI['appendUsage']>[0]

export interface MemoryJob {
  profile: Bot
  read: ReturnType<typeof evidenceReader>['read']
  owner: Member
  signal: AbortSignal
}

export function stageRunner(call: BotChannel, models: () => ModelRuntime, runChild: ChildRunner,
  currentTurn: () => { bot: Bot; foreground?: AbortSignal; signal: AbortSignal; member: Member; channelTurn?: string; runtime?: string },
  appendUsage: (record: UsageRecord, coverage?: SubagentResult['costCoverage'], owner?: Member | null) => void) {
  const start: StartRun = details => trackRun(call, details)
  let answeredBy: SubagentResult['answeredBy']
  const runStage = async <T extends { output: string; formatError?: string }>(role: Stage | 'memory', systemPrompt: string, payload: object,
    project: (text: string) => T, images?: ImageContent[], job?: MemoryJob, native?: ImageContent[]) => {
    const { bot, foreground, signal, member } = currentTurn()
    const current = job?.profile ?? bot, settings = current.settings
    const owner = job ? job.owner : member
    const model = (role === 'memory' ? settings.memoryProfile.model : settings.models[role]) ?? current.model
    const selected = selectModel(models(), model)
    const requested = botThinkingLevel(settings, role)
    const level = requested ? clampThinkingLevel(selected, requested) : getSupportedThinkingLevels(selected)[0]
    const execution = childExecution(runChild, start, settings, { role, model, thinkingLevel: level, reflection: !foreground && role !== 'memory' })
    const perception = role === 'understanding' && !!foreground
    const memorySearch = !!current.embedding && (perception || role === 'memory')
    const result = await execution.invoke({ name: role, task: JSON.stringify(payload),
      botStage: { systemPrompt, memorySearch, perception, images, native, readEvidence: job?.read } },
      job?.signal ?? foreground ?? signal, owner?.observer(role))
    const projected = result.status === 'completed' ? project(result.text) : undefined
    // A projection failure belongs to this stage. Retain usage and continue the original turn.
    execution.finish(result, projected?.output, projected?.formatError)
    if (role === 'action') answeredBy = result.answeredBy
    execution.record(result, usage => appendUsage({ kind: `bot_${role}`, ...usage }, result.costCoverage, owner ?? null), result.answeredBy)
    if (!projected) throw new Error(result.text)
    return projected
  }
  const stage = async (role: Stage, prompt: string, payload: object) =>
    (await runStage(role, prompt, payload, output => ({ output }))).output

  async function memberAction(name: 'group' | 'wakeup', label: string, workerPlugins: string, workerPrompt: string,
    payload: object, signal: AbortSignal, project: (raw: string, usedTools: boolean, toolCompleted?: boolean) => string | undefined, images?: ImageContent[], channel?: GroupTurn, native?: ImageContent[]) {
    const { bot, member, channelTurn, runtime } = currentTurn()
    const guest = channel && !channel.channelOwner && runtime
      ? (tool: string, args: Record<string, unknown>) => guestInput(channel, guestDirectory(runtime, channel), tool, args)
      : undefined
    const externalChannel = !!channel
    const model = actionModel(bot), level = botThinkingLevel(bot.settings, 'action')
    const execution = childExecution(runChild, start, bot.settings, { role: name === 'group' ? 'action' : 'wakeup', task: label, model, thinkingLevel: level,
      ...(channel && { channelTurn: channel.id }) })
    const workerSession = SessionManager.inMemory(bot.cwd)
    const reply = await execution.invoke({ name, ...(name === 'group' ? { botGroup: { images, externalChannel, owner: channel?.channelOwner, guest, native, messaging: !!channelTurn, replyImage: channel?.channelProvider === 'onebot11' } } : { botWakeup: true }),
      workerSession, workerPlugins, workerPrompt, task: JSON.stringify(payload)
    }, signal, member?.observer('action'))
    execution.record(reply, usage => appendUsage({ kind: 'bot_' + name, ...usage }, reply.costCoverage))
    // Each action has a fresh SDK session. Keep tool receipts even across compaction.
    const entries = workerSession.getEntries()
    const tools = toolReceipts(entries)
    const toolCompleted = toolOnlyComplete(tools, 'toolsOnly' in payload && payload.toolsOnly === true)
    const required = reply.status === 'completed' && name === 'group' && !externalChannel && bot.settings.mode === 'cognition'
    // Only internal group turns may use earlier speech. Channels publish the final answer or real tool receipts.
    const raw = required && !replyLines(reply.text).length && !tools.incomplete.length && !toolCompleted
      ? beforeTools(entries) : reply.text
    let text = reply.status === 'completed' ? project(raw, tools.used, toolCompleted) : ''
    const issue = toolIssue(tools)
    if (issue) execution.progress(issue)
    const receiptSummary = name === 'wakeup' && text === undefined && tools.names.length
      ? '已收到成功回执：' + tools.names.join('、') + '。模型未提供有效摘要。' : undefined
    if (receiptSummary && toolCompleted) text = ''
    const lines = channel ? (channel.reading ? groupReplyLines : channelReplyLines) : replyLines
    const visible = name === 'group' && text ? lines(text).map(line => line.text).join('\n') : text
    const error = text === undefined ? issue ?? '唤醒结果格式错误：需要非空 summary 和可选的文字 message。'
      : required && !visible ? issue ?? replyError(visible, true, toolCompleted) : undefined
    if (error) {
      reply.status = 'failed'
      reply.text = error
    }
    execution.finish(reply, receiptSummary ?? visible, reply.status === 'completed' ? undefined : reply.text)
    return { reply, text: text ?? '', workerSession, tools, receiptSummary }
  }

  return { runStage, stage, memberAction, get answeredBy() { return answeredBy } }
}

export type RunStage = ReturnType<typeof stageRunner>['runStage']
