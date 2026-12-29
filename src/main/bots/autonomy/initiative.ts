import type { Bot, BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { wakeTime } from './wakeup'
import { memoryPolicy } from '../feedback/memory-policy'
import type { Receipt } from '../feedback/audience'

export type Publish = (text: string) => void | string | boolean | Promise<void | string | boolean>

// A thought can speak now or schedule a future action. Both use the profile at execution.
export function initiative(bot: Bot, profile: () => Promise<Bot>, idle: () => boolean,
  tools: () => readonly string[], planActivity: BotChannel, publish: Publish) {
  const mayAct = (current: Bot) => current.settings.reflection === 'proactive' &&
    current.settings.thoughts?.initiative !== 0 && memoryPolicy(current).available && idle()
  const canPlan = (current: Bot) => current.wakeup?.enabled &&
    !current.settings.disabledCapabilities?.includes(`tool:${ONEIRON_TOOLS.wakeup}`) &&
    tools().includes(ONEIRON_TOOLS.wakeup)
  return {
    async speak(text: string) {
      const latest = await profile()
      const now = Date.now()
      if (!mayAct(latest) || (latest.wakeup?.enabled && wakeTime(now, latest.wakeup) > now)) return false
      return publish(text)
    },
    activity: canPlan(bot) ? {
      plans: bot.wakeup?.plans?.map(p => p.intent) ?? [],
      async schedule(plan: { intent: string; seconds: number }) {
        const latest = await profile()
        if (!mayAct(latest) || !canPlan(latest) || latest.wakeup?.plans?.some(p => p.intent === plan.intent)) return false
        const result = await planActivity({ action: 'wakeup', edit: { operation: 'schedule', ...plan } }) as { changedId?: string }
        return result?.changedId ?? true
      }
    } : undefined
  }
}

// Both spontaneous thoughts and scheduled wakes publish into the permanent private session.
export async function publishInitiative(text: string, paused: boolean, publish: Publish) {
  if (!text || paused) return { spoken: false }
  const id = await publish(text)
  const receipt: Receipt | undefined = typeof id === 'string'
    ? { person: 'user', id, text, at: Date.now() } : undefined
  return { spoken: id !== false, receipt }
}
