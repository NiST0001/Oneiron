import { affect, levels, recoverFatigue, type Affect, type Resting } from './affect'
import { reception, type FeedbackState } from '../feedback/responses'
import type { Receipt } from '../feedback/audience'
import { established, type Topic, type TopicEvidence } from '../thinking/topic'
import { ageTopics, recordInterest } from '../thinking/topic-state'
import type { RecallMode, ThoughtSettings } from '../../../shared/bots'
import type { LongTermState } from '../thinking/long-term'
import type { MirrorState } from '../thinking/mirror'
import { lingering, type FeelingState } from './feelings'
import type { DissonanceState } from './dissonance'
import { noteConversation, type TempoState } from './tempo'
export { tempo } from './tempo'

export const recallLabels = { weight: '重要记忆', recent: '近期联想', mood: '情绪关联', neglected: '久未回想', random: '随机回忆' }

export function recallMode(settings: ThoughtSettings, mood: string | undefined, draw: number): RecallMode {
  const r = draw * 100
  if (r >= settings.randomness) return 'weight'
  const roll = r * 65 / settings.randomness
  if (roll < 25) return 'recent'
  if (roll < 40) return mood ? 'mood' : 'weight'
  return roll < 55 ? 'neglected' : 'random'
}

export interface Rhythm extends LongTermState, MirrorState, FeelingState, DissonanceState, TempoState {
  at: number; fatigue?: number; topics: Topic[]
  resting?: Resting
  rapport?: { value: number; at: number }
  practice?: { days: number; last: number }
  moodAnchor?: { emotion: string; id: string }
  myQQ?: string[]
  affect?: Affect; responses?: FeedbackState; receipts?: (Receipt & { topic: string; behavior: string })[]; lastContact?: number
}

type CurrentRhythm = Rhythm & { affect: Affect }
const hour = 3600_000
export function recover(previous?: Rhythm, at = Date.now()) {
  return experience(previous, 'read', undefined, undefined, at)
}

export function experience(previous: Rhythm | undefined, event: Parameters<typeof affect>[1], evidence?: TopicEvidence, change?: unknown, at = Date.now()): CurrentRhythm {
  const hours = previous ? Math.max(0, at - previous.at) / hour : 0
  const topics = ageTopics(previous?.topics ?? [], hours)
  const interest = topics.reduce((best, { interest }) =>
    interest && established(interest) ? Math.max(best, interest.strength) : best, 0) / 100
  const rapport = previous?.rapport, practice = previous?.practice
  const decay = (since: number) => 0.5 ** (Math.max(0, at - since) / (30 * 24 * hour))
  const target = levels(previous?.resting, interest, reception(previous?.responses, at),
    rapport ? rapport.value * decay(rapport.at) : 0,
    practice ? Math.tanh(practice.days * decay(practice.last) / 10) : 0)
  const { fatigue, ...saved } = previous ?? {}
  const prior = previous?.affect ?? (fatigue == null ? undefined :
    { ...affect(undefined, 'read', undefined, at), fatigue: recoverFatigue(fatigue, hours) })
  const current: CurrentRhythm = { ...saved, at, topics,
    affect: affect(prior, event, change, at, target) }
  if (previous?.feelings) current.feelings = lingering(previous, at)
  if (event === 'chat') {
    current.lastContact = at
    current.activity = noteConversation(current)
  }
  if (event === 'chat' || event === 'tool') current.lastEffort = at
  if (event === 'tool') {
    const old = current.practice
    const days = old ? Math.max(0, current.at - old.last) / (24 * hour) : 0
    if (!old || days >= 1) current.practice = { days: 1 + (old?.days ?? 0) * 0.5 ** (days / 30), last: current.at }
  }
  if (evidence) recordInterest(topics, evidence)
  return current
}

export { motivation, thoughtPlan } from '../thinking/motivation'
