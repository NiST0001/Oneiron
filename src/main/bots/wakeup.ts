import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import type { WakeEdit, WakePlan, WakeSettings } from '../../shared/bots'
import { JsonSettingsStore, writeAtomicJson } from '../atomic-json-file'
import { readJson } from './repository'

export const wakeDefaults: WakeSettings = { enabled: false, speak: false, quietStart: '', quietEnd: '' }
type Schedule = WakeSettings & { plans: WakePlan[] }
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
  private dispatching?: string
  constructor(directory: string, private readonly fire: (id: string) => Promise<string>) {
    super('Bot wakeup')
    this.file = join(directory, 'wakeup.json')
  }
  private load() { return readJson<Schedule>(this.file, { ...wakeDefaults, plans: [] }) }
  read() { return this.enqueue(() => this.load()) }
  activate(active: boolean) {
    this.active = active
    clearTimeout(this.timer)
    if (active) this.refresh()
  }
  private refresh(delay = 0) {
    if (!this.closed && this.active) void this.enqueue(async () => this.arm(await this.load(), delay))
      .catch(error => console.warn('[oneiron] wake schedule:', error))
  }
  private arm(state: Schedule, delay = 0) {
    clearTimeout(this.timer)
    const plan = state.plans[0]
    if (this.closed || !this.active || this.running || !state.enabled || !plan) return
    const now = Date.now(), due = wakeTime(Math.max(plan.at, now + delay), state)
    this.timer = setTimeout(() => {
      const fired = Date.now()
      if (fired < due || wakeTime(fired, state) > fired) return this.refresh()
      this.dispatching = plan.id
      let retry = 0
      let failed = false
      this.running = this.fire(plan.id).then(status => {
        if (status === 'busy') retry = 2000
        failed = status === 'failed'
      }, error => {
        console.warn('[oneiron] wake dispatch:', error)
        failed = true
      }).finally(() => {
        const claimed = !this.dispatching
        this.dispatching = undefined
        this.running = undefined
        if (!failed || claimed) this.refresh(retry)
      })
    }, Math.min(0x7fffffff, due - now))
    this.timer.unref()
  }
  update(edit: WakeEdit = { operation: 'list' }, preferences?: WakeSettings) {
    return this.enqueue(async () => {
      const state = await this.load()
      if (preferences) {
        const { enabled, speak, quietStart, quietEnd } = preferences
        checkWakeHours(preferences)
        Object.assign(state, { enabled, speak, quietStart, quietEnd })
      } else if (edit.operation === 'list') return state
      else if (!state.enabled || !this.active) throw new Error('自主唤醒已关闭')
      const { operation, id, seconds } = edit
      if (operation !== 'list') {
        const plan = operation === 'schedule' ? undefined : state.plans.find(item => item.id === id)
        if (operation !== 'schedule' && !plan) throw new Error('唤醒计划已执行或已取消')
        if (plan) state.plans.splice(state.plans.indexOf(plan), 1)
        if (operation !== 'cancel') {
          const intent = edit.intent?.trim() ?? plan?.intent
          const at = seconds === undefined ? plan?.at : Date.now() + seconds * 1000
          if (!intent || !at || (seconds !== undefined && (!Number.isSafeInteger(seconds) || seconds < 1)) || !Number.isFinite(new Date(at).getTime())) throw new Error('请填写唤醒意图和正整数秒数')
          state.plans.push({ id: plan?.id ?? randomUUID(), at, intent })
          state.plans.sort((a, b) => a.at - b.at)
        }
      }
      await writeAtomicJson(this.file, state)
      this.arm(state)
      return state
    })
  }
  claim(id: string) {
    return this.enqueue(async () => {
      const state = await this.load(), plan = state.plans[0], now = Date.now()
      if (!this.active || !state.enabled || this.dispatching !== id || plan?.id !== id || plan.at > now || wakeTime(now, state) > now) return null
      state.plans.shift()
      await writeAtomicJson(this.file, state)
      this.dispatching = undefined
      return { ...plan, speak: state.speak }
    })
  }
  override async shutdown() {
    this.activate(false)
    await Promise.all([super.shutdown(), this.running])
  }
}
