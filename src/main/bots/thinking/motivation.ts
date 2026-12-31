import type { ThoughtSettings } from '../../../shared/bots'
import { continuation, signals } from './motives'
import type { recover, Rhythm } from '../evolution/rhythm'
import { fatiguePressure, type Affect } from '../evolution/affect'
import { tempo } from '../evolution/tempo'
import { established, novelty } from './topic'
import { interestsOf, urgesOf } from './topic-state'

function inclinations(rhythm: Rhythm) {
  const all = interestsOf(rhythm.topics), interests = all.filter(established)
  const urges = urgesOf(rhythm.topics).map(m => ({ ...m, strength: Math.round(m.strength) }))
  const clock = tempo(rhythm)
  const fatigue = rhythm.affect?.fatigue ?? rhythm.fatigue ?? 0
  const factors = new Map(rhythm.topics.map(row => [row.topic, novelty(row)]))
  // Change spontaneous selection only. Status, evidence and promised follow-ups retain their strength.
  const weighted = <T extends { topic: string; strength: number }>(items: T[]) => items.map(item => ({ ...item,
    strength: item.strength * factors.get(item.topic)! })).sort((a, b) => b.strength - a.strength)
  const candidates = weighted(all), threads = weighted(urges)
  const interest = candidates.find(established)?.strength ?? 0
  const pace = Math.round(100 + Math.max(interest, threads[0]?.strength ?? 0) * 0.75 - fatigue * 0.65 + clock.timing * 20)
  const drive = { urges, pace, affect: rhythm.affect, fatigue: Math.round(fatigue),
    interests: interests.map(({ topic, strength }) => ({ topic, strength: Math.round(strength) })) }
  return { candidates, threads, drive, clock, interest }
}

export function motivation(rhythm: Rhythm) {
  return inclinations(rhythm).drive
}

// Keep the same readings across recall. Only draw for direction and initiative after context arrives.
export function thoughtDrive(current: ReturnType<typeof recover>, settings: ThoughtSettings, random: () => number) {
  const { candidates: interests, threads, drive, clock, interest: strongest } = inclinations(current)
  const thread = threads.length && settings.randomness ? continuation(threads, current.affect.focus, random()) : undefined
  const pressure = fatiguePressure(drive.fatigue)
  return {
    interests, drive, thread,
    rest: () => pressure > 0 && random() < pressure,
    plan(now: number, lastInteraction?: number, interest = strongest, longingStrength = 0) {
      const last = Math.max(lastInteraction ?? 0, current.lastContact ?? 0)
      const cues = { ...signals(threads, last, now, longingStrength), tempo: clock }
      cues.boost += clock.timing * 0.45
      return { cues, ...thoughtPlan(settings, current.affect, random, 1 - pressure, interest, cues) }
    }
  }
}

export function thoughtPlan(settings: ThoughtSettings, mind: Affect, random: () => number, energy = 1, interest = 0,
  cues?: ReturnType<typeof signals>) {
  const social = (mind.social - 50) / 50
  const curiosity = (mind.curiosity - 50) / 50
  const contact = (cues?.contact ?? 0) + (cues?.relationship ?? 0)
  const choices: [string, number][] = [
    ['回忆经历', 1], ['想起某个人', 1 + social * 0.6 + contact], ['回顾未完成的事', 1 + (cues?.follow ?? 0)],
    ['重新审视观点', 1 - social * 0.5], ['探索新问题', 1 + curiosity * 0.8 + interest / 100 + (cues?.curiosity ?? 0)],
    ['分享新发现', (cues?.share ?? 0) + mind.sharing / 100], ['想象未来', 1 + curiosity * 0.4 + (cues?.timing ?? 0)], ['发呆', 0.6 - social * 0.3]
  ]
  let ticket = random() * choices.reduce((sum, [, w]) => sum + w, 0)
  const direction = settings.randomness && random() * 100 < settings.randomness
    ? choices.find(([, w]) => (ticket -= w) < 0)![0] : '回忆经历'
  const p = settings.initiative / 100 * energy
  // Fatigue already scales p. Keep the configured initiative at normal capacity.
  const willingness = social - (1 + social) * 0.7 * Math.max(0, 1 - mind.tolerance / 75)
  const baseline = p + willingness * p * (1 - p)
  const bias = Math.max(-1, Math.min(1, (cues?.boost ?? 0) + (mind.energy - 85) / 100 + (mind.satisfaction - 50) / 200))
  return { direction, consider: random() < baseline + bias * baseline * (1 - baseline),
    moodShift: Math.round((random() * 2 - 1) * settings.moodSwing) }
}
