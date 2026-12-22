import { mindOf } from '../../shared/bots'
import type { BotCollection } from './collection'
import { botReflectionIdleDelay } from './cognition-reflection-schedule'
import { reviews } from './reflection'

export interface BotReflectionSchedulerPort {
  bots: Pick<BotCollection, 'list' | 'open'>
  reflect(cwd: string, sessionPath: string): Promise<string>
}

/** One software-owned timer per active cognition Bot; fires while the conversation stays closed. */
export class BotReflectionScheduler {
  private readonly timers = new Map<string, NodeJS.Timeout>()
  private readonly running = new Set<string>()
  private stopped = false

  constructor(private readonly port: BotReflectionSchedulerPort) {}

  async start() {
    await this.refresh()
  }

  changed() {
    void this.refresh().catch(error => console.warn('[oneiron] bot reflection schedule failed:', error))
  }

  async refresh() {
    if (this.stopped) return
    const rows = await this.port.bots.list()
    if (this.stopped) return
    const active = new Set(rows.filter(row => row.status === 'active' && row.mode === 'cognition').map(row => row.botId))
    for (const [botId, timer] of this.timers) {
      if (!active.has(botId)) { clearTimeout(timer); this.timers.delete(botId) }
    }
    for (const botId of active) {
      if (!this.timers.has(botId) && !this.running.has(botId)) this.schedule(botId)
    }
  }

  stop() {
    this.stopped = true
    for (const timer of this.timers.values()) clearTimeout(timer)
    this.timers.clear()
  }

  private schedule(botId: string) {
    if (this.stopped) return
    const timer = setTimeout(() => {
      this.timers.delete(botId)
      if (this.stopped) return
      this.running.add(botId)
      void this.run(botId).catch(error => console.warn('[oneiron] bot reflection failed:', error)).finally(() => {
        this.running.delete(botId)
        this.changed()
      })
    }, botReflectionIdleDelay())
    timer.unref()
    this.timers.set(botId, timer)
  }

  private async run(botId: string) {
    const row = (await this.port.bots.list()).find(item => item.botId === botId)
    if (!row || row.status !== 'active' || row.mode !== 'cognition') return
    const bot = await this.port.bots.open(botId)
    const sessionPath = bot.sessionPath
    if (bot.settings.mode !== 'cognition' || !sessionPath) return
    const reflection = bot.settings.reflection
    if (!reflection || !bot.embedding || !reviews(mindOf(bot.settings), reflection === 'proactive')) return
    await this.port.reflect(bot.cwd, sessionPath)
  }
}
