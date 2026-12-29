import { affect, type Affect } from './cognition/affect'
import type { FeedbackState } from './cognition/feedback'
import type { Receipt } from './cognition/audience'
import { fadeMotives, type Urge, type signals } from './motives'
import type { RecallMode, ThoughtSettings } from '../../shared/bots'

export const recallLabels = { weight: '重要记忆', recent: '近期联想', mood: '情绪关联', neglected: '久未回想', random: '随机回忆' }

export function recallMode(settings: ThoughtSettings, mood: string | undefined, draw: number): RecallMode {
  const r = draw * 100
  if (r >= settings.randomness) return 'weight'
  const roll = r * 65 / settings.randomness
  if (roll < 25) return 'recent'
  if (roll < 40) return mood ? 'mood' : 'weight'
  return roll < 55 ? 'neglected' : 'random'
}

interface Interest { topic: string; strength: number; sources: string[] }
export interface Rhythm {
  at: number; fatigue: number; interests: Interest[]
  urges?: Urge[]; affect?: Affect; responses?: FeedbackState; receipts?: (Receipt & { topic: string; behavior: string })[]; lastContact?: number
}

const hour = 3600_000
export function recover(previous?: Rhythm, at = Date.now()): Rhythm {
  const hours = previous ? Math.max(0, at - previous.at) / hour : 0
  const interests = (previous?.interests ?? []).map(item => ({
    ...item, strength: item.strength * 0.5 ** (hours / (30 * 24))
  })).filter(item => item.strength >= 1)
  const mind = affect(previous?.affect ?? { ...affect(undefined, 'read', undefined, at),
    fatigue: Math.max(0, (previous?.fatigue ?? 0) - hours * 20) }, 'read', undefined, at)
  return { ...previous, at, interests, urges: fadeMotives(previous?.urges ?? [], hours), fatigue: mind.fatigue, affect: mind }
}

export function experience(previous: Rhythm | undefined, event: Parameters<typeof affect>[1], evidence?: { topic: string; id: string }, change?: unknown) {
  const current = recover(previous)
  current.affect = affect(current.affect, event, change, current.at)
  current.fatigue = current.affect.fatigue
  if (event === 'chat') current.lastContact = current.at
  if (evidence) {
    const { topic, id } = evidence
    const item = current.interests.find(row => row.topic.toLowerCase() === topic.toLowerCase())
    if (!item) current.interests.push({ topic, strength: 15, sources: [id] })
    else if (!item.sources.includes(id)) {
      item.sources = [...item.sources, id]
      item.strength += (100 - item.strength) * 0.18
    }
    current.interests.sort((a, b) => b.strength - a.strength)
  }
  return current
}

export function motivation(rhythm: Rhythm) {
  const urges = (rhythm.urges ?? []).map(m => ({ ...m, strength: Math.round(m.strength) }))
  const interest = rhythm.interests.find(item => item.sources.length > 1)?.strength ?? 0
  const pace = Math.round(100 + Math.max(interest, urges[0]?.strength ?? 0) * 0.75 - rhythm.fatigue * 0.65)
  return {
    urges, pace, affect: rhythm.affect,
    fatigue: Math.round(rhythm.fatigue),
    interests: rhythm.interests.filter(item => item.sources.length > 1)
      .map(({ topic, strength }) => ({ topic, strength: Math.round(strength) }))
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
  const baseline = p + social * p * (1 - p)
  const bias = Math.max(-1, Math.min(1, (cues?.boost ?? 0) + (mind.energy - 85) / 100 + (mind.satisfaction - 50) / 200))
  return { direction, consider: random() < baseline + bias * baseline * (1 - baseline),
    moodShift: Math.round((random() * 2 - 1) * settings.moodSwing) }
}
