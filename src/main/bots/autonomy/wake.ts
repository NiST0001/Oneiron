import type { Bot, WakePlan } from '../../../shared/bots'
import { assessmentPrompt } from '../feedback/deviation'
import type { thoughtStatus } from '../evolution/state'
import { nextStep, type WakeResult } from '../thinking/goal'
import { appendHistory, wakeProgress } from '../operation-history'
import type { Receipt } from '../feedback/audience'
import type { Psyche } from '../thinking/psyche'
import { structured } from '../runtime/structured'
import { toolGuidance } from '../action/tools'
import type { managedSessions } from '../action/workers'
import { actionPrompt, stagePrompts, type stageRunner } from '../runtime/stages'

export class WakeTurn {
  readonly receipts: Receipt[] = []
  psyche?: Psyche
  drive?: Awaited<ReturnType<typeof thoughtStatus>>
  private nextStep?: string
  constructor(readonly id: string, readonly immediate = false) {}

  link({ plans, changedId }: { plans: WakePlan[]; changedId?: string }, continueGoal = false) {
    const changed = plans.find(plan => plan.id === changedId)
    // Immediate turns have no claimed plan for the scheduler to use as previousId.
    if (changed && (changed.previousId === this.id || (continueGoal && !changed.previousId))) {
      this.nextStep = changed.id
    } else if (!plans.some(plan => plan.id === this.nextStep && !plan.previousId)) {
      this.nextStep = nextStep(plans, this.id, this.nextStep)
    }
  }

  finish(runtime: string, record: WakeRecord, status: string, model: unknown): WakeResult {
    const at = Date.now(), { id, nextStep } = this
    try { appendHistory(runtime, 'wakeup', at, { ...record, planId: id, status, model, nextStep }) }
    catch (error) { console.warn('记录唤醒历史失败', error) }
    return { id, at, status, nextStep, decision: record.decision, immediateGoalId: record.immediateGoalId, summary: record.summary, assessment: record.assessment }
  }
}

export interface WakeRecord {
  source?: string
  decision?: WakeResult['decision']
  immediateGoalId?: string
  assessment?: unknown
  started: number
  intent: string
  scheduled?: number
  previousId?: string
  summary?: string
  message?: string
  error?: string
}

export function wakeContext(runtime: string, plan: WakePlan) {
  let progress: ReturnType<typeof wakeProgress> | undefined
  try { if (plan.previousId) progress = wakeProgress(runtime, plan.previousId) }
  catch (error) { console.warn('读取上次唤醒记录失败', error) }
  const intent = [plan.intent, plan.progress && '已记录进度：' + plan.progress, progress?.summary && '本目标最近进展：' + progress.summary].filter(Boolean).join('\n')
  return { intent, progress }
}

export async function wakeAction(bot: Bot, record: WakeRecord, details: object, signal: AbortSignal,
  active: readonly string[], workerPlugins: string,
  workers: ReturnType<typeof managedSessions>, memberAction: ReturnType<typeof stageRunner>['memberAction']) {
  const cognitive = bot.settings.mode === 'cognition'
  const outputFormat = '仅返回 JSON，summary 必填且非空：{"summary":"实际结果与后续安排","message":"想主动告诉用户的话"}，无话想说时省略 message。' +
    ('activeGoal' in details ? assessmentPrompt : '')
  const prompt = actionPrompt(bot, 'wakeup', cognitive && stagePrompts(bot).prompt('action'),
    cognitive ? '这是自主唤醒，按方案执行授权范围内的工作。' : '这是定时唤醒。按 intent 核对现状并执行授权范围内的后续工作。上次活动和近期对话仅作背景。',
    toolGuidance(active, 'wakeup'),
    outputFormat)
  if (cognitive) await workers.beginTurn()
  signal.throwIfAborted()
  signal.addEventListener('abort', workers.abort, { once: true })
  return memberAction('wakeup', record.intent, workerPlugins, prompt, {
    ...details, outputFormat
  }, signal, raw => {
    const result = structured<{ message?: string; summary?: string; assessment?: unknown }>(raw)
    if (typeof result?.summary !== 'string' || !result.summary.trim() ||
      (result.message !== undefined && typeof result.message !== 'string')) return
    record.summary = result.summary.trim()
    if ('activeGoal' in details) record.assessment = result.assessment
    return result.message?.trim() ?? ''
  }).finally(() => {
    signal.removeEventListener('abort', workers.abort)
    return cognitive ? workers.close() : undefined
  })
}
