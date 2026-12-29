import type { BotCollection } from '../collection'
import { botReflectionIdleDelay } from './reflection-cycle'

export interface BotReflectionSchedulerPort {
  bots: Pick<BotCollection, 'list' | 'open' | 'reflectionEnabled'> & Partial<Pick<BotCollection, 'thoughtPace'>>
  reflect(cwd: string, sessionPath: string): Promise<string>
}

/** One software-owned timer per active cognition Bot; fires while the conversation stays closed. */
export class BotReflectionScheduler {
  private readonly timers = new Map<string, NodeJS.Timeout>()
  private readonly running = new Set<string>()
  private stopped = false
  private active = new Set<string>()

  constructor(private readonly port: BotReflectionSchedulerPort) {}

  async start() {
    await this.refresh()
  }

  changed() {
    void this.refresh().catch(error => console.warn('[oneiron] bot reflection schedule failed:', error))
  }

  async refresh() {
    if (this.stopped) return
    const active = new Set<string>()
    this.active = active
    const rows = await this.port.bots.list()
    if (this.stopped || active !== this.active) return
    for (const row of rows) {
      if (row.status === 'active' && row.mode === 'cognition') active.add(row.botId)
    }
    for (const [botId, timer] of this.timers) {
      if (!active.has(botId)) { clearTimeout(timer); this.timers.delete(botId) }
    }
    await Promise.all([...active].map(async botId => {
      const enabled = await this.port.bots.reflectionEnabled(botId)
      if (active !== this.active || this.stopped) return
      if (enabled === false) {
        active.delete(botId)
        clearTimeout(this.timers.get(botId))
        this.timers.delete(botId)
      } else if (!this.timers.has(botId) && !this.running.has(botId)) await this.schedule(botId)
    }))
  }

  stop() {
    this.stopped = true
    for (const timer of this.timers.values()) clearTimeout(timer)
    this.timers.clear()
  }

  private async schedule(botId: string) {
    const pace = await this.port.bots.thoughtPace?.(botId).catch(error => {
      console.warn('[oneiron] bot thought pace:', error)
      return 100
    })
    if (this.stopped || !this.active.has(botId) || this.timers.has(botId) || this.running.has(botId)) return
    const timer = setTimeout(() => {
      this.timers.delete(botId)
      if (this.stopped) return
      this.running.add(botId)
      void this.run(botId).catch(error => console.warn('[oneiron] bot reflection failed:', error)).finally(() => {
        this.running.delete(botId)
        if (!this.stopped && this.active.has(botId)) return this.schedule(botId)
      })
    }, botReflectionIdleDelay(pace))
    timer.unref()
    this.timers.set(botId, timer)
  }

  private async run(botId: string) {
    const active = this.active
    if (!await this.port.bots.reflectionEnabled(botId, true)) {
      if (active === this.active) active.delete(botId)
      return
    }
    const { cwd, sessionPath } = await this.port.bots.open(botId)
    if (sessionPath) await this.port.reflect(cwd, sessionPath)
  }
}
