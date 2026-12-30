import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import type { WakeEdit, WakePlan, WakeSettings } from '../../../shared/bots'
import { JsonSettingsStore, writeAtomicJson } from '../../atomic-json-file'
import { appendHistory } from '../operation-history'
import type { Rhythm } from '../evolution/rhythm'
import { goalStep } from '../thinking/goal'
import { readJson } from '../repository'

export const wakeDefaults: WakeSettings = { enabled: false, quietStart: '', quietEnd: '' }
export type Completion = { id: string; at: number; summary: string; stageMet: boolean }
type Schedule = WakeSettings & { plans: WakePlan[]; initialAt?: number; completed?: Completion[] }

// An explicit plan supersedes the one-time wake on enable.
function upcoming(state: Schedule): WakePlan | undefined {
  if (!state.enabled) return
  const pending = state.plans.find(plan => !plan.interrupted)
  if (pending) return pending
  if (state.initialAt) return { id: 'initial:' + state.initialAt, at: state.initialAt,
    intent: '自主活动：回顾自身目标、相关记忆与近期进展，选择有价值且在授权范围内的下一步。可安排未来活动，无合适事项时休息。' }
}
function snapshot(state: Schedule, claimed?: string, retry?: WakePlan) {
  const next = upcoming(state)
  const { initialAt: _initial, completed: _completed, ...settings } = state
  const plans = state.plans.filter(plan => plan.id !== claimed)
  const earliest = retry && retry.id === next?.id ? retry.at : 0
  return { ...settings, plans, next: next && {
    ...next, at: wakeTime(Math.max(Date.now(), next.at, earliest), state)
  } }
}
const clock = /^([01]\d|2[0-3]):[0-5]\d$/

export function checkWakeHours({ quietStart, quietEnd }: WakeSettings) {
  if ((quietStart || quietEnd) && !(clock.test(quietStart) && clock.test(quietEnd))) throw new Error('免打扰起止时间请填写 HH:MM')
}

export function wakeTime(at: number, { quietStart, quietEnd }: WakeSettings) {
  if (!quietStart || quietStart === quietEnd) return at
  const date = new Date(at), time = date.toTimeString().slice(0, 5)
  const overnight = quietStart > quietEnd
  if (overnight ? time >= quietEnd && time < quietStart : time < quietStart || time >= quietEnd) return at
  if (overnight && time >= quietStart) date.setDate(date.getDate() + 1)
  const [hour, minute] = quietEnd.split(':').map(Number)
  return date.setHours(hour!, minute!, 0, 0)
}

/** One queue and one next deadline per bot. Only the idle runtime consumes a plan. */
export class WakeSchedule extends JsonSettingsStore {
  private readonly file: string
  private timer?: NodeJS.Timeout
  private active = false
  private running?: Promise<void>
  private controller?: AbortController
  private dispatching?: string
  private claimed?: string
  private retry?: WakePlan
  constructor(private readonly directory: string, private readonly fire: (id: string, signal: AbortSignal) => Promise<string>) {
    super('Bot wakeup')
    this.file = join(directory, 'wakeup.json')
  }
  private async load(): Promise<Schedule> {
    const { speak, autonomous, idleAt: _legacy, ...state } = await readJson<Schedule & { speak?: boolean; autonomous?: boolean; idleAt?: number }>(
      this.file, { ...wakeDefaults, plans: [] })
    // Legacy timer-only grants did not cover recurring work and unsolicited messages.
    if (speak !== undefined && !(speak && autonomous)) state.enabled = false
    return state
  }
  read() { return this.enqueue(async () => snapshot(await this.load(), this.claimed, this.retry)) }
  activate(active: boolean) {
    this.active = active
    clearTimeout(this.timer)
    if (active) this.refresh()
    else this.controller?.abort()
  }
  private refresh() {
    if (!this.closed && this.active) void this.enqueue(async () => this.arm(await this.load()))
      .catch(error => console.warn('[oneiron] wake schedule:', error))
  }
  private arm(state: Schedule) {
    clearTimeout(this.timer)
    const { next: plan } = snapshot(state, this.claimed, this.retry)
    if (this.closed || !this.active || this.running || !state.enabled || !plan) return
    const now = Date.now(), due = plan.at
    this.timer = setTimeout(() => {
      const fired = Date.now()
      if (fired < due || wakeTime(fired, state) > fired) return this.refresh()
      this.dispatching = plan.id
      this.retry = undefined
      this.running = this.dispatch(plan)
    }, Math.min(0x7fffffff, due - now))
    this.timer.unref()
  }
  private async dispatch(plan: WakePlan) {
    const { id } = plan
    const controller = new AbortController()
    this.controller = controller
    let status = 'failed'
    try {
      status = await this.fire(id, controller.signal)
      if (status === 'completed' && this.claimed === id) {
        await this.enqueue(async () => {
          const state = await this.load()
          state.plans = state.plans.filter(plan => plan.id !== id)
          await writeAtomicJson(this.file, state)
        })
      }
    } catch (error) {
      if (!controller.signal.aborted) console.warn('[oneiron] wake dispatch:', error)
    } finally {
      this.controller = undefined
      if (!controller.signal.aborted && !this.claimed && (status === 'busy' || status === 'failed')) {
        this.retry = { ...plan, at: Date.now() + (status === 'busy' ? 2000 : 60_000) }
      }
      this.claimed = this.dispatching = undefined
      this.running = undefined
      this.refresh()
    }
  }
  update(edit: WakeEdit = { operation: 'list' }, preferences?: WakeSettings) {
    return this.enqueue(async () => {
      const state = await this.load()
      if (preferences) {
        const { enabled, quietStart, quietEnd } = preferences
        checkWakeHours(preferences)
        if (enabled && !state.enabled && !state.plans.length) state.initialAt = Date.now() + 60_000
        if (!enabled) delete state.initialAt
        Object.assign(state, { enabled, quietStart, quietEnd })
      } else if (edit.operation === 'list') return snapshot(state, this.claimed, this.retry)
      else if (!state.enabled || !this.active) throw new Error('自主活动已关闭')
      const { operation, id, seconds, review, expected } = edit
      let history: object | undefined
      let changedId: string | undefined
      if (operation !== 'list') {
        const plan = operation === 'schedule' ? undefined : state.plans.find(item =>
          item.id === id && id !== this.claimed && (!item.interrupted || preferences))
        if (operation !== 'schedule' && !plan) throw new Error('唤醒计划已执行或已取消')
        if (expected && (plan?.updatedAt !== expected.updatedAt || plan?.intent !== expected.intent || plan.at !== expected.at))
          throw new Error('计划已更新，请重新核对')
        if (plan) state.plans.splice(state.plans.indexOf(plan), 1)
        const now = Date.now()
        if (plan && (operation === 'cancel' || operation === 'complete')) {
          const done = operation === 'complete'
          if (done && (preferences || !review?.evidence?.trim() || review.id !== plan.id || review.progress))
            throw new Error('请提供计划对应的实际结果原文')
          // Keep outstanding links in the same commit as removal, including across a restart.
          if (done) {
            const { rhythm } = await readJson<{ rhythm?: Rhythm }>(join(this.directory, 'reflection.json'), {})
            const linked = new Set([...(rhythm?.goals ?? []), ...(rhythm?.topics ?? []).flatMap(t => t.motives)].map(m => m.scheduled))
            state.completed = (state.completed ?? []).filter(c => linked.has(c.id))
            if (linked.has(plan.id)) state.completed.push({ id: plan.id, at: now, summary: review!.evidence!, stageMet: review!.stageMet === true })
          }
          history = { started: now, scheduled: plan.at, planId: plan.id, intent: plan.intent, previousId: plan.previousId,
            status: done ? 'completed' : 'cancelled', resolution: done ? now < plan.at ? 'early' : 'done' : 'cancelled',
            summary: review?.evidence, source: review?.tool, stageMet: review?.stageMet === true }
        } else {
          const intent = edit.intent?.trim() ?? plan?.intent
          const at = seconds === undefined ? (plan?.interrupted ? undefined : plan?.at) : Date.now() + seconds * 1000
          if (!intent || !at || (seconds !== undefined && (!Number.isSafeInteger(seconds) || seconds < 1)) || !Number.isFinite(new Date(at).getTime())) throw new Error('请填写唤醒意图和正整数秒数')
          delete state.initialAt
          changedId = plan && !plan.interrupted ? plan.id : randomUUID()
          state.plans.push({ ...goalStep(changedId, plan, edit.continueGoal ? this.claimed : undefined), at, intent, updatedAt: now,
            progress: review?.progress?.trim() || (intent === plan?.intent ? plan.progress : undefined) })
          state.plans.sort((a, b) => a.at - b.at)
        }
      }
      await writeAtomicJson(this.file, state)
      if (history) {
        try { appendHistory(this.directory, 'wakeup', Date.now(), history) }
        catch (error) { console.warn('[oneiron] wake history:', error) }
      }
      if (!state.enabled) this.controller?.abort()
      if (!state.enabled || this.retry?.id === id) this.retry = undefined
      this.arm(state)
      return { ...snapshot(state, this.claimed, this.retry), ...(changedId && { changedId }) }
    })
  }
  claim(id: string) {
    return this.enqueue(async () => {
      const state = await this.load(), plan = upcoming(state), now = Date.now()
      if (!this.active || !state.enabled || this.controller?.signal.aborted || this.dispatching !== id || plan?.id !== id || plan.at > now || wakeTime(now, state) > now) return null
      // A crash after claim can leave external effects. Preserve the intent for explicit rescheduling.
      state.plans = state.plans.filter(item => item.id !== id)
      state.plans.push({ ...plan, interrupted: true })
      delete state.initialAt
      await writeAtomicJson(this.file, state)
      this.claimed = id
      this.dispatching = undefined
      return plan
    })
  }
  override async shutdown() {
    this.activate(false)
    await this.running
    await super.shutdown()
  }
}
