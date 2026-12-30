import type { ThoughtRange } from '../../../shared/bots'
import type { BotCollection } from '../collection'
import { botReflectionIdleDelay, reflectionInterval } from './reflection-cycle'

export interface BotReflectionSchedulerPort {
  bots: Pick<BotCollection, 'list' | 'open' | 'reflectionEnabled' | 'thoughtTiming'>
  reflect(cwd: string, sessionPath: string): Promise<string>
}

const minute = 60_000
interface Clock {
  timer?: NodeJS.Timeout
  randomAt?: number
  range?: ThoughtRange
  retryAt?: number
  reviewedAt?: number
  handledDue?: number
  busy?: boolean
  dirty?: boolean
  revision?: number
}

/** Random and state-driven reviews share one clock, including while the conversation stays closed. */
export class BotReflectionScheduler {
  private readonly clocks = new Map<string, Clock>()
  private stopped = false
  private revision = 0

  constructor(private readonly port: BotReflectionSchedulerPort) {}

  async start() {
    await this.refresh()
  }

  changed() {
    void this.refresh().catch(error => console.warn('[oneiron] bot reflection schedule failed:', error))
  }

  async refresh() {
    if (this.stopped) return
    const revision = ++this.revision
    const rows = await this.port.bots.list()
    if (revision !== this.revision) return
    const candidates = rows.filter(row => row.status === 'active' && row.mode === 'cognition')
    const ids = new Set(candidates.map(row => row.botId))
    for (const id of this.clocks.keys()) if (!ids.has(id)) this.retire(id)
    await Promise.all([...ids].map(async botId => {
      const enabled = await this.port.bots.reflectionEnabled(botId)
      if (revision !== this.revision) return
      if (enabled === false) return this.retire(botId)
      const clock: Clock = this.clocks.get(botId) ?? {}
      clock.revision = revision
      this.clocks.set(botId, clock)
      await this.signal(botId)
    }))
  }

  stop() {
    this.stopped = true
    ++this.revision
    for (const clock of this.clocks.values()) clearTimeout(clock.timer)
    this.clocks.clear()
  }

  private retire(botId: string) {
    const clock = this.clocks.get(botId)
    clearTimeout(clock?.timer)
    // A re-enabled Bot still waits for its previous dispatch to settle.
    if (clock?.busy) clock.revision = undefined
    else this.clocks.delete(botId)
  }

  private async release(botId: string, clock: Clock) {
    clock.busy = false
    if (clock.revision === undefined) this.clocks.delete(botId)
    else if (clock.dirty) await this.signal(botId)
  }

  async signal(botId: string): Promise<void> {
    const clock = this.clocks.get(botId)
    if (!clock || clock.revision !== this.revision) return
    if (clock.busy) { clock.dirty = true; return }
    clearTimeout(clock.timer)
    clock.busy = true
    clock.dirty = false
    try {
      const timing = await this.port.bots.thoughtTiming(botId)
      if (clock.revision !== this.revision || clock.dirty) return
      const now = Date.now()
      const { range } = timing
      if (clock.randomAt === undefined || clock.range?.minMinutes !== range.minMinutes || clock.range.maxMinutes !== range.maxMinutes) {
        clock.range = range
        clock.randomAt = now + botReflectionIdleDelay(timing.pace, undefined, range)
      }
      const due = timing.dueAt === clock.handledDue ? undefined : timing.dueAt
      const last = Math.max(timing.lastReviewAt ?? -Infinity, clock.reviewedAt ?? -Infinity)
      // Only the random candidate follows the user range. State-driven reviews
      // keep their own ten-minute spacing even when the random minimum is shorter.
      const random = Math.max(clock.randomAt, last + range.minMinutes * minute)
      const triggered = Math.max(due ?? Infinity, last + reflectionInterval)
      const at = Math.max(Math.min(random, triggered), clock.retryAt ?? 0)
      clock.timer = setTimeout(() => void this.run(botId, clock, due), Math.max(0, at - now))
      clock.timer.unref()
    } catch (error) {
      console.warn('[oneiron] bot thought timing:', error)
      if (clock.revision === this.revision && !clock.dirty) {
        clock.timer = setTimeout(() => void this.signal(botId), minute)
        clock.timer.unref()
      }
    } finally { await this.release(botId, clock) }
  }

  private async run(botId: string, clock: Clock, due?: number) {
    const current = () => clock.revision === this.revision && !clock.dirty
    if (!current()) return
    clock.busy = true
    try {
      const enabled = await this.port.bots.reflectionEnabled(botId, true)
      if (!current()) return
      if (!enabled) return this.retire(botId)
      const { cwd, sessionPath } = await this.port.bots.open(botId)
      if (!current()) return
      const startedAt = Date.now()
      const result = sessionPath && await this.port.reflect(cwd, sessionPath)
      if (result === '当前会话不空闲，跳过本次自发思维' || result === '已有到期唤醒计划，稍后再思考') {
        clock.retryAt = Date.now() + minute
        return
      }
      clock.reviewedAt = Date.now()
      if (due !== undefined && due <= startedAt && result !== '自发思维休息') clock.handledDue = due
      clock.retryAt = undefined
      clock.randomAt = undefined
    } catch (error) {
      console.warn('[oneiron] bot reflection failed:', error)
      // A failed reflection may already have used a model. Resume at the next random opportunity.
      clock.handledDue = due
      clock.randomAt = clock.retryAt = undefined
    } finally {
      clock.dirty = true
      await this.release(botId, clock)
    }
  }
}
