import type { Bot, BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { wakeTime } from './wakeup'
import { memoryPolicy } from '../feedback/memory-policy'
import type { Receipt } from '../feedback/audience'
import type { Psyche } from '../thinking/psyche'

export type Immediate = Pick<Psyche, 'release' | 'disclosure' | 'fulfill' | 'load' | 'planReviews'> & { habit?: string; source?: string; message?: string; intent: string; decision: string; goalId?: string; contact?: Psyche['contact'] }

export type Publish = (text: string) => void | string | boolean | Promise<void | string | boolean>

export function canPlan(current: Bot, tools: readonly string[]) {
  return !!current.wakeup?.enabled &&
    !current.settings.disabledCapabilities?.includes(`tool:${ONEIRON_TOOLS.wakeup}`) &&
    tools.includes(ONEIRON_TOOLS.wakeup)
}

export async function scheduleActivity(current: Bot, tools: readonly string[], call: BotChannel,
  { intent, seconds }: { intent: string; seconds: number }, continuation?: { signal: AbortSignal }) {
  if (!canPlan(current, tools) || current.wakeup?.plans?.some(p => p.intent === intent)) return false
  const result = await call({ action: 'wakeup', edit: { operation: 'schedule', intent, seconds,
    ...(continuation && { continueGoal: true }) } }, continuation?.signal) as { changedId?: string }
  return result?.changedId ?? true
}

// Speaking, acting now and scheduling all use the profile at dispatch.
export function initiative(bot: Bot, profile: () => Promise<Bot>, idle: () => boolean,
  tools: () => readonly string[], planActivity: BotChannel, publish: Publish, execute?: (action: Immediate, current: Bot) => Promise<void | { spoken: boolean; receipt?: Receipt }>) {
  const mayAct = (current: Bot) => current.settings.reflection === 'proactive' &&
    current.settings.thoughts?.initiative !== 0 && memoryPolicy(current).available && idle()
  const canActNow = (current: Bot) => {
    const now = Date.now()
    return !current.wakeup?.enabled || wakeTime(now, current.wakeup) <= now
  }
  return {
    async speak(text: string) {
      const latest = await profile()
      if (!mayAct(latest) || !canActNow(latest)) return false
      return publish(text)
    },
    activity: {
      canPlan: canPlan(bot, tools()),
      plans: bot.wakeup?.plans?.map(p => p.intent) ?? [],
      now: execute && (async (action: Immediate) => {
        const latest = await profile()
        if (!mayAct(latest) || !canActNow(latest) || (latest.wakeup?.next && latest.wakeup.next.at <= Date.now())) return
        if (action.message || (canPlan(latest, tools()) && !latest.wakeup?.plans?.some(p => p.intent === action.intent))) {
          return execute(action, latest)
        }
      }),
      async schedule(plan: { intent: string; seconds: number }) {
        const latest = await profile()
        return mayAct(latest) && scheduleActivity(latest, tools(), planActivity, plan)
      }
    }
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
