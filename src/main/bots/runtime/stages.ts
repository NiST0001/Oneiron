import { clampThinkingLevel, getSupportedThinkingLevels, type ImageContent, type Usage } from '@earendil-works/pi-ai'
import { SessionManager, type ExtensionAPI, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { botThinkingLevel, childTurnLimit, mindOf, type Bot, type BotChannel, type BotModel, type BotRun, type Stage } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import type { SubagentSettings } from '../../../shared/subagents'
import type { createSubagentRunner, SubagentResult } from '../../agent/subagents'
import { channelReplyLines, groupReplyLines } from '../channels/replies'
import { guestDirectory, guestInput } from '../channels/guest'
import type { GroupTurn } from '../groups'
import type { groupActivity } from '../groups/activity'
import type { evidenceReader } from '../memory-evidence'
import { responsibilities } from '../prompts'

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

export function actionModel(bot: Bot) {
  return bot.settings.models.action ?? bot.model
}

export function selectModel(runtime: ModelRuntime, { provider, id }: BotModel) {
  const model = runtime.getModel(provider, id)
  if (!model) throw new Error(`找不到模型 ${provider}/${id}`)
  return model
}

const stageLimits = (level: SubagentSettings['defaultThinkingLevel'], settings: Bot['settings']): SubagentSettings => ({
  maxParallel: 1, timeoutMinutes: Number.MAX_SAFE_INTEGER,
  maxTurns: childTurnLimit(settings.stageMaxTurns),
  maxResultChars: Number.MAX_SAFE_INTEGER, defaultThinkingLevel: level
})

export function stagePrompts(bot: Bot, modelMemory: boolean) {
  const custom = bot.settings.customStages
  const get = (role: Stage) => {
    const stage = custom.enabled ? custom.stages[role] : undefined
    return stage?.prompt.trim() || stage?.outputSchema?.trim() ? stage : undefined
  }
  const mind = mindOf(bot.settings)
  const prompt = (role: Stage, grouped = false) => {
    const extra = get(role)?.prompt.trim()
    const base = responsibilities(role, mind, !!bot.embedding && modelMemory, grouped)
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

export function stageRunner(call: BotChannel, models: () => ModelRuntime, runChild: ReturnType<typeof createSubagentRunner>,
  currentTurn: () => { bot: Bot; foreground?: AbortSignal; signal: AbortSignal; member: Member; qqTurn?: string; runtime?: string },
  appendUsage: (record: UsageRecord, coverage?: SubagentResult['costCoverage'], owner?: Member | null) => void) {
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
    // Stages use the session signal and their own turn cap, independent of subagent batches.
    const limits = stageLimits(level, settings)
    const { done, progress } = trackRun(call, { role, model, thinkingLevel: level, reflection: !foreground && role !== 'memory' })
    const perception = role === 'understanding' && !!foreground
    const memorySearch = !!current.embedding && (perception || role === 'memory')
    const result = await runChild({ name: role, model, task: JSON.stringify(payload),
      botStage: { systemPrompt, memorySearch, perception, images, native, readEvidence: job?.read } },
      job?.signal ?? foreground ?? signal, progress, limits, owner?.observer(role)).catch(error => {
        done('failed', undefined, String(error))
        throw error
      })
    const projected = result.status === 'completed' ? project(result.text) : undefined
    // A projection failure belongs to this stage. Retain usage and continue the original turn.
    const error = result.status === 'failed' ? result.text : projected?.formatError
    done(projected?.formatError ? 'failed' : result.status, result.usage ? [result.usage] : [], error, projected?.output)
    if (role === 'action') answeredBy = result.answeredBy
    if (result.usage) appendUsage({ kind: `bot_${role}`, provider: result.answeredBy?.provider ?? model.provider,
      model: result.answeredBy?.model ?? model.id, usage: result.usage }, result.costCoverage, owner ?? null)
    if (!projected) throw new Error(result.text)
    return projected
  }
  const stage = async (role: Stage, prompt: string, payload: object) =>
    (await runStage(role, prompt, payload, output => ({ output }))).output

  async function memberAction(name: 'group' | 'wakeup', label: string, workerPlugins: string, workerPrompt: string,
    payload: object, signal: AbortSignal, project: (raw: string, usedTools: boolean, toolCompleted?: boolean) => string | undefined, images?: ImageContent[], channel?: GroupTurn, native?: ImageContent[]) {
    const { bot, member, qqTurn, runtime } = currentTurn()
    const guest = channel && !channel.channelOwner && runtime
      ? (tool: string, args: Record<string, unknown>) => guestInput(channel, guestDirectory(runtime, channel), tool, args)
      : undefined
    const externalChannel = !!channel
    const model = actionModel(bot), level = botThinkingLevel(bot.settings, 'action')
    const { done, progress } = trackRun(call, { role: name === 'group' ? 'action' : 'wakeup', task: label, model, thinkingLevel: level,
      ...(channel && { channelTurn: channel.id }) })
    const workerSession = SessionManager.inMemory(bot.cwd)
    const reply = await runChild({ name, model, ...(name === 'group' ? { botGroup: { images, externalChannel, owner: channel?.channelOwner, guest, native, qq: !!qqTurn, replyImage: channel?.channelProvider === 'onebot11' } } : { botWakeup: true }),
      workerSession, workerPlugins, workerPrompt, task: JSON.stringify(payload)
    }, signal, progress, stageLimits(level, bot.settings), member?.observer('action')).catch(error => { done('failed', [], String(error)); throw error })
    if (reply.usage) appendUsage({ kind: 'bot_' + name, provider: model.provider, model: model.id, usage: reply.usage }, reply.costCoverage)
    // Each action has a fresh SDK session. Keep tool receipts even across compaction.
    const receipts = name === 'group' ? workerSession.getEntries().flatMap(e =>
      e.type === 'message' && e.message.role === 'toolResult' ? [e.message] : []) : []
    // Inside a group oneiron_group only accepts an image send to this group.
    // External sends are confirmed separately by the channel adapter.
    const toolCompleted = receipts.some(m => !m.isError &&
      (('toolsOnly' in payload && payload.toolsOnly === true) || (!externalChannel && m.toolName === ONEIRON_TOOLS.group)))
    const text = reply.status === 'completed' ? project(reply.text, receipts.length > 0, toolCompleted) : ''
    if (text === undefined) {
      reply.status = 'failed'
      reply.text = '唤醒结果格式错误：需要非空 summary 和可选的文字 message。'
    }
    const visible = channel && text ? (channel.reading
      ? groupReplyLines(text) : channelReplyLines(text)).map(line => line.text).join('\n') : text
    done(reply.status, reply.usage ? [reply.usage] : [], reply.status === 'completed' ? undefined : reply.text, visible)
    return { reply, text: text ?? '', workerSession }
  }

  return { runStage, stage, memberAction, get answeredBy() { return answeredBy } }
}

export type RunStage = ReturnType<typeof stageRunner>['runStage']
