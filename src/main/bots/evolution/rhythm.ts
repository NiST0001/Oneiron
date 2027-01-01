import { affect, levels, type Affect, type Resting } from './affect'
import { noteParticipation, restingConnection, settleExchange, type ChatExperience, type Participation } from './social'
import { retention } from './decay'
import { reception, type FeedbackState } from '../feedback/responses'
import type { Receipt, Speaker } from '../feedback/audience'
import { established, type Topic, type TopicEvidence } from '../thinking/topic'
import { ageTopics, recordInterest } from '../thinking/topic-state'
import type { RecallMode, ThoughtSettings } from '../../../shared/bots'
import type { LongingState } from './longing'
import type { HabitState } from './habits'
import type { OccasionState } from './occasions'
import type { NeedState } from '../autonomy/needs'
import type { EventState } from '../autonomy/events'
import type { LongTermState } from '../thinking/long-term'
import type { VoiceState } from './voice'
import type { MirrorState } from '../thinking/mirror'
import { lingering, type FeelingState, type Relief } from './feelings'
import type { DissonanceState } from './dissonance'
import type { TempoState } from './tempo'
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

export interface Rhythm extends NeedState, EventState, LongingState, HabitState, OccasionState, LongTermState, VoiceState, MirrorState, FeelingState, DissonanceState, TempoState {
  at: number; fatigue?: number; topics: Topic[]
  work?: { end: number; hours: number }
  resting?: Resting
  rapport?: { value: number; at: number; bonds?: Record<string, number> }
  conversationDensity?: number
  practice?: { days: number; last: number }
  moodAnchor?: { emotion: string; id: string }
  myQQ?: string[]
  affect?: Affect; responses?: FeedbackState; receipts?: (Receipt & { topic: string; behavior: string; relief?: Relief })[]; lastContact?: number
}

type CurrentRhythm = Rhythm & { affect: Affect }
const hour = 3600_000
export function recover(previous?: Rhythm, at = Date.now()) {
  return experience(previous, 'read', undefined, undefined, at)
}

export function applyDelivery(previous: Rhythm | undefined, participation: Participation, speakers: Speaker[], at = Date.now()) {
  const rhythm = experience(previous, 'delivery', undefined, undefined, at, participation, speakers)
  settleExchange(rhythm, speakers, participation.experience, participation.cost)
  return rhythm
}

export function experience(previous: Rhythm | undefined, event: Parameters<typeof affect>[1], evidence?: TopicEvidence, change?: unknown, at = Date.now(),
  chat?: ChatExperience, speakers: Speaker[] = []): CurrentRhythm {
  const hours = previous ? Math.max(0, at - previous.at) / hour : 0
  const topics = ageTopics(previous?.topics ?? [], hours)
  const interest = topics.reduce((best, { interest }) =>
    interest && established(interest) ? Math.max(best, interest.strength) : best, 0) / 100
  const rapport = previous?.rapport, practice = previous?.practice
  const decay = (since: number) => retention(Math.max(0, at - since), 30 * 24 * hour)
  const target = levels(previous?.resting, interest, reception(previous?.responses, at),
    restingConnection(rapport, at),
    practice ? Math.tanh(practice.days * decay(practice.last) / 10) : 0)
  const { fatigue, ...saved } = previous ?? {}
  const prior = previous?.affect ?? (fatigue == null ? undefined :
    { ...affect(undefined, 'read', undefined, previous!.at, target), fatigue })
  // After contact, solitude gradually rebuilds social drive over its own half-life.
  if (previous?.lastContact != null) target.social += 9
  const next = { ...saved, at, topics }
  if (event === 'delivery' || (event === 'chat' && !chat?.listening)) chat = noteParticipation(next, speakers, chat)
  const current = Object.assign(next, { affect: affect(prior, event, change, at, target, previous?.resting, chat) })
  if (previous?.feelings) current.feelings = lingering(previous, at)
  if (event === 'chat' || event === 'tool') current.lastEffort = at
  if (event === 'tool') {
    const old = current.practice
    const days = old ? Math.max(0, current.at - old.last) / (24 * hour) : 0
    if (!old || days >= 1) current.practice = { days: 1 + (old?.days ?? 0) * retention(days, 30), last: current.at }
  }
  if (evidence) recordInterest(topics, evidence)
  return current
}

export { motivation, thoughtPlan } from '../thinking/motivation'
