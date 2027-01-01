import type { Speaker } from '../feedback/audience'
import { retention } from './decay'

// Only these abstract habits can transfer between conversations. Words stay local.
export const habits = ['直说', '先共情', '留白', '反问', '自嘲', '接梗', '比喻', '口语短句', '详细解释', '语气词', '表情', '叠词', '省略号', '分条', '追问', '复述', '客套开场', '总结收尾'] as const
export type Habit = typeof habits[number]
export interface VoiceChoice {
  seq?: number; try?: Habit; phrase?: string; context?: string
  previous?: string; about?: '短语' | '技巧'; effect?: '喜欢' | '反感'; reason?: string
}
export interface Trial { id: string; habit?: Habit; person?: string }
type Score = { value: number; at: number }
type Phrase = { text: string; context: string; at: number; used?: number; feedback?: Score }
type Profile = { scores?: Partial<Record<Habit, Score>> }
type Scene = Profile & {
  phrases?: Phrase[]
  people?: (Profile & { person: string })[]
  last?: Trial & { phrase?: string; opening: string; repeated: boolean; length: number; questions: number; reviewed?: boolean }
}
export interface VoiceState { voice?: (Scene & { room?: string })[] }
const age = (score: Score, at: number) => score.value * retention(Math.max(0, at - score.at), 30 * 86_400_000)
const identity = (s: Speaker) => s.profileId ?? s.person

function scene(state: VoiceState, room?: string) {
  const rows = state.voice = [...(state.voice ?? [])]
  const index = rows.findIndex(s => s.room === room)
  const current = { ...rows[index], room }
  if (index < 0) rows.push(current)
  else rows[index] = current
  return current
}

function adjust(profile: Profile, habit: Habit, delta: number, at: number) {
  const prior = profile.scores?.[habit]
  const value = (prior ? age(prior, at) : 0) + delta
  profile.scores = { ...profile.scores, [habit]: { at, value: Math.tanh(value / 4) * 4 } }
}

// A decision can observe local usage and review the preceding utterance even if it stays silent.
export function learnVoice(state: VoiceState, speakers: Speaker[], choice: VoiceChoice | undefined, at: number, evidence?: string) {
  const author = choice?.seq == null && speakers.length === 1 ? speakers[0] : speakers.find(s => s.seq === choice?.seq)
  if (!author?.replyId || !choice || !evidence) return
  const person = identity(author)
  const current = scene(state, author.room)
  const phrase = typeof choice.phrase === 'string' && choice.phrase.trim()
  const context = typeof choice.context === 'string' && choice.context.trim()
  if (phrase && context && evidence.includes(phrase)) {
    const words = recentPhrases(current, at)
    current.phrases = [{ ...words.find(p => p.text === phrase), text: phrase, context, at },
      ...words.filter(p => p.text !== phrase)]
  }
  const last = current.last
  if (!last || !(last.habit || last.phrase) || last.reviewed || last.id !== choice.previous || last.id === author.replyId ||
      (last.person && last.person !== person) || typeof choice.reason !== 'string' || !choice.reason.trim() || !evidence.includes(choice.reason)) return
  const delta = choice.effect === '喜欢' ? 1 : choice.effect === '反感' ? -1 : 0
  if (!delta) return
  const phraseFeedback = choice.about === '短语' || (!choice.about && !last.habit)
  if (phraseFeedback ? !last.phrase : !last.habit) return
  current.last = { ...last, reviewed: true }
  if (phraseFeedback) current.phrases = current.phrases?.map(p => p.text === last.phrase
    ? { ...p, feedback: { value: (p.feedback ? age(p.feedback, at) : 0) + delta, at } } : p)
  if (phraseFeedback || !last.habit) return
  const peer = { ...current.people?.find(p => p.person === person), person }
  adjust(peer, last.habit, delta, at)
  current.people = [peer, ...(current.people ?? []).filter(p => p.person !== person)]
  adjust(current, last.habit, delta, at)
}

export function trial(speakers: Speaker[], choice?: VoiceChoice): Trial | undefined {
  const id = speakers.at(-1)?.replyId
  if (!id) return
  const target = speakers.length === 1 ? speakers[0] : speakers.find(s => s.seq === choice?.seq)
  return { id, person: target && identity(target), habit: choice?.try && habits.includes(choice.try) ? choice.try : undefined }
}

export function spoken(state: VoiceState & { at: number }, room: string | undefined, attempt: Trial | undefined, sent: string) {
  const text = sent.trim()
  if (!attempt || !text || text === '[[PASS]]') return
  const current = scene(state, room)
  if (current.last?.id === attempt.id) return
  const chars = Array.from(text)
  const opening = chars.slice(0, 6).join('')
  const phrase = recentPhrases(current, state.at).find(p => text.includes(p.text))?.text
  if (phrase) current.phrases = current.phrases?.map(p => p.text === phrase ? { ...p, used: (p.used ?? 0) + 1 } : p)
  current.last = { ...attempt, phrase, opening, repeated: opening.length >= 4 && opening === current.last?.opening,
    length: chars.length, questions: text.match(/[?？]/g)?.length ?? 0 }
}

function tendencies(profile: Profile | undefined, at: number) {
  const result: Partial<Record<Habit, number>> = {}
  for (const habit of habits) {
    const score = profile?.scores?.[habit]
    if (score) {
      const value = Math.round(age(score, at) * 10) / 10
      if (value) result[habit] = value
    }
  }
  return result
}

export function personalVoice(state: VoiceState, at: number) {
  const result: Partial<Record<Habit, number>> = {}
  for (const habit of habits) {
    const values = state.voice?.flatMap(row => {
      const score = row.scores?.[habit]
      return score ? [age(score, at)] : []
    }) ?? []
    const total = values.reduce((sum, value) => sum + value, 0)
    if (values.filter(v => v * total > 0 && Math.abs(v) >= 0.5).length >= 2)
      result[habit] = Math.round(total / values.length * 10) / 10
  }
  return result
}

function recentPhrases(scene: Scene, at: number) {
  return (scene.phrases ?? []).filter(p => at - p.at < 30 * 86_400_000)
}

export function voiceView(state: VoiceState, speakers: Speaker[], at: number) {
  const current = state.voice?.find(row => row.room === speakers[0]?.room)
  if (!current || !speakers.length) return
  const { last } = current
  return { local: tendencies(current, at),
    people: Array.from(new Map(speakers.map(s => [identity(s), s])).values()).flatMap(s => {
      const profile = current.people?.find(p => p.person === identity(s))
      return profile ? [{ seq: s.seq, habits: tendencies(profile, at) }] : []
    }),
    phrases: recentPhrases(current, at).slice(0, 5).map(({ text, context, used, feedback }) =>
      ({ text, context, used, feedback: feedback && Math.round(age(feedback, at) * 10) / 10 })),
    last: last && { previous: !last.reviewed && (last.habit || last.phrase) ? last.id : undefined, habit: last.habit, phrase: last.phrase,
      repeated: last.repeated, length: last.length, questions: last.questions } }
}
