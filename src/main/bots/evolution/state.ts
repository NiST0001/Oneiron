import { join } from 'node:path'
import { toolMind, type Mind, type BotChannel, type Fact, type WakePlan } from '../../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../../atomic-json-file'
import type { Receipt } from '../feedback/audience'
import { absorb, choices, identity, perspective, rememberAccounts, responses, withheld, type Psyche, type Speakers } from '../thinking/psyche'
import type { cognitionContext } from '../cognition/store'
import { importTopics, interestsOf, type LegacyTopics } from '../thinking/topic-state'
import { messageSource, type TopicEvidence } from '../thinking/topic'
import { reconcile, type WakeResult } from '../thinking/motives'
import { readJson } from '../repository'
import { applyDelivery, recover, tempo, type Rhythm } from './rhythm'
import type { Completion } from '../autonomy/wakeup'
import { advanceNeeds } from '../autonomy/needs'
import { recordEvents } from '../autonomy/events'
import { advanceMotives, settleMotives, type Review } from '../feedback/fulfillment'
import { conversationPace } from '../thinking/social-drive'
import { relationshipCost, type Participation } from './social'
import { applyWork, type Work } from './workload'
import { learnVoice, personalVoice, spoken, trial, voiceView } from './voice'
import { noteHabit } from './habits'
import { noteLonging, projectContactLimits } from './longing'
import { noteOccasion } from './occasions'
import { thoughtTriggers } from '../autonomy/triggers'
import { reconcileGoals, reviseGoal, settleGoal } from './goals'
import { dissonanceContext } from './dissonance'
import { feelingView } from './feelings'

type Observation = {
  input?: Psyche; speakers?: Speakers; sent?: Receipt[]; wake?: WakeResult
  privateText?: string; voiceEvidence?: string; expressed?: string; work?: Work; pending?: Participation
}

export interface Mood { emotion: string | null; state: string | null; updatedAt?: number; settlesAt?: number }
export interface Thought { continuedFrom?: string; activity?: string; at: number; direction: string; source: string; memories: string[]; summary: string; spoken: boolean }
interface Reflection { rhythm?: Rhythm; thoughts?: Thought[]; recent: string[]; lastReviewAt: number | null; lastMessageAt: number | null }

export async function readMood(root: string) {
  const saved = await readJson<Mood | null>(join(root, 'emotion-state.json'), null)
  if (saved?.settlesAt && saved.settlesAt <= Date.now()) return { emotion: '平静', state: '良好', updatedAt: saved.settlesAt }
  return { ...saved, emotion: saved?.emotion || '平静', state: saved?.state || '良好' }
}

type StoredReflection = Omit<Reflection, 'rhythm'> & {
  rhythm?: Rhythm | (Omit<Rhythm, 'topics'> & LegacyTopics)
}

async function readReflection(root: string): Promise<Reflection> {
  const { rhythm: saved, ...state } = await readJson<StoredReflection>(join(root, 'reflection.json'),
    { recent: [], lastReviewAt: null, lastMessageAt: null })
  if (!saved) return state
  let rhythm: Rhythm
  if ('topics' in saved) rhythm = saved
  else {
    const { interests, urges, ...rest } = saved
    rhythm = { ...rest, topics: importTopics({ interests, urges }) }
  }
  const scheduled = rhythm.topics.flatMap(row => row.motives.filter(m => m.scheduled))
  if (scheduled.length || rhythm.goals?.some(goal => goal.scheduled)) {
    // The on-disk schedule includes the claimed plan hidden from the editable list.
    const schedule = await readJson<{ plans: WakePlan[]; completed?: Completion[] } | null>(join(root, 'wakeup.json'), null)
    for (const result of schedule?.completed ?? []) {
      if (!rhythm.goals?.some(g => g.scheduled === result.id) && !scheduled.some(m => m.scheduled === result.id)) continue
      const previous = rhythm
      rhythm = recover(previous, Math.max(previous.at, result.at))
      advanceNeeds(previous, rhythm, false)
      const goal = settleGoal(rhythm, { ...result, status: 'completed', decision: 'now',
        assessment: { met: result.stageMet, evidence: result.summary } }, result.at)
      if (goal?.assessment?.met) settleMotives(rhythm, { achieved: true }, toolMind)
      for (const topic of rhythm.topics) topic.motives = topic.motives.filter(m => m.scheduled !== result.id)
      rhythm.topics = rhythm.topics.filter(t => t.interest || t.motives.length)
    }
    if (schedule) reconcileGoals(rhythm, schedule.plans, Date.now())
    if (schedule && scheduled.some(m => !schedule.plans.some(p => p.id === m.scheduled))) {
      // Apply elapsed time while the old plan is still attached. Cancellation resumes decay from here.
      const prior = rhythm
      rhythm = recover(prior)
      advanceNeeds(prior, rhythm, false)
      reconcile(rhythm.topics.flatMap(row => row.motives), schedule.plans)
    }
  }
  return { ...state, rhythm }
}

export async function reflectionTiming(root: string, people = true, mood = true): Promise<{ pace: number; dueAt?: number; lastReviewAt?: number }> {
  const { rhythm, lastReviewAt } = await readReflection(root)
  const { dueAt } = thoughtTriggers(rhythm, Date.now(), people, mood)
  return { pace: choices(recover(rhythm)).pace, dueAt, lastReviewAt: lastReviewAt ?? undefined }
}

export async function thoughtStatus(root: string, accounts?: string[] | null, mind?: Mind, wakeId?: string, immediateGoalId?: string) {
  const { rhythm, thoughts, lastReviewAt, lastMessageAt } = await readReflection(root)
  if (rhythm && accounts) rhythm.myQQ = accounts
  const current = recover(rhythm)
  return { thoughts, lastReviewAt, lastMessageAt, ...choices(current),
    ...(wakeId && { activeGoal: current.goals?.find(goal =>
      immediateGoalId ? goal.id === immediateGoalId && !goal.scheduled : goal.scheduled === wakeId) }), ...(mind && { inner: innerView(current, mind, true) }) }
}

export function innerView(rhythm: Rhythm, mind: Mind, privateTopics = false) {
  const { saturation, ...clock } = tempo(rhythm)
  const interests = privateTopics && new Set(interestsOf(rhythm.topics).map(i => i.topic))
  return {
    tempo: { ...clock, ...(interests && { saturation: saturation.filter(row => interests.has(row.topic)) }) },
    ...(mind.mood && { feelings: feelingView(rhythm, rhythm.at) }),
    ...((mind.awareness || mind.values) && { dissonance: dissonanceContext(rhythm) })
  }
}

export function reflectionState(root: string, call: BotChannel, currentMind = () => toolMind, notify?: () => Promise<void>) {
  const emotion = () => readMood(root)
  const saveMood = async (change: Partial<Mood>, settlesAt?: number) => {
    const old = await emotion()
    const next = { emotion: change.emotion || old.emotion, state: change.state || old.state, updatedAt: Date.now(), ...(settlesAt && { settlesAt }) }
    await writeAtomicJson(join(root, 'emotion-state.json'), next)
    return next
  }
  let accounts: string[] | null | undefined
  const context = async (query: string, facts?: Fact[]) => {
    const result = await call({ action: 'cognition', query, ...(accounts === undefined && { withAccounts: true }),
      ...(facts?.length && { memoryIds: facts.map(m => m.id) }) }) as Awaited<ReturnType<typeof cognitionContext>>
    if (accounts === undefined) accounts = result.accounts
    return result
  }
  const read = async () => {
    const state = await readReflection(root)
    if (accounts && state.rhythm) state.rhythm.myQQ = accounts
    return state
  }
  // Serialize only the read-modify-write; model calls stay outside the queue.
  let pending = Promise.resolve()
  const update = (event: Parameters<typeof absorb>[1], data: Observation & {
    delivery?: { participation: Participation; audience: Speakers; text: string }
    review?: Review; succeeded?: readonly string[]; mind?: Mind; interest?: TopicEvidence
  }, apply?: (state: Reflection, rhythm: Rhythm) => void) => {
    const mind = data.mind ?? currentMind()
    const result = pending.then(async () => {
      const state = await read()
      const { input, speakers, wake, privateText, sent, interest } = data
      const previous = state.rhythm ?? (data.work && recover(undefined, data.work.start))
      // Delivery confirms participation; the incoming speakers were already recorded at reading.
      const peers = mind.network ? data.delivery?.audience ?? speakers ?? [] : []
      const rhythm = data.delivery
        ? applyDelivery(previous, data.delivery.participation, peers)
        : absorb(previous, event, input, speakers, wake, interest, { ...mind, social: mind.people, pending: data.pending })
      if (mind.growth && mind.memory) {
        if (event === 'chat' && speakers) {
          learnVoice(rhythm, speakers, input?.voice, rhythm.at, privateText ?? data.voiceEvidence)
          if (data.expressed) spoken(rhythm, undefined, trial(speakers, input?.voice), data.expressed)
        }
        if (data.delivery) {
          const { audience, participation, text } = data.delivery
          spoken(rhythm, audience[0]?.room, participation.voice, text)
        }
      }
      if (event === 'rest') delete rhythm.work
      else if (data.work) applyWork(rhythm, data.work, input, event, mind.mood,
        relationshipCost(rhythm.rapport, peers, rhythm.at))
      advanceMotives(state.rhythm, rhythm, data.review)
      if (event === 'chat' && privateText !== undefined && speakers?.[0]?.replyId) {
        const id = speakers[0].replyId
        reviseGoal(rhythm, input?.goal, rhythm.at)
        noteOccasion(rhythm, input?.occasion, id, privateText)
        noteHabit(rhythm, input?.habit, messageSource(id), speakers[0].at)
      }
      if (event === 'wake' && wake?.decision === 'now' && wake.status === 'completed') {
        noteHabit(rhythm, input?.habit, 'wake:' + wake.id)
      }
      const goal = wake && settleGoal(rhythm, wake, rhythm.at)
      const achieved = wake?.decision === 'now' && wake.status === 'completed' && goal?.assessment?.met
      if (wake?.decision !== 'later') recordEvents(state.rhythm, rhythm, event, mind)
      state.rhythm = rhythm
      if (privateText) rememberAccounts(rhythm, input?.myQQ, privateText)
      apply?.(state, rhythm)
      settleMotives(rhythm, { ...data, achieved }, mind)
      if (mind.people) noteLonging(rhythm, speakers ?? [], sent ?? [])
      if (rhythm.myQQ) projectContactLimits(rhythm)
      const ids = state.rhythm.myQQ
      if (ids && ids !== accounts) {
        const saved = await call({ action: 'user.accounts', accounts: ids })
        if (Array.isArray(saved)) accounts = saved
      }
      if (accounts) delete state.rhythm.myQQ
      await writeAtomicJson(join(root, 'reflection.json'), state)
      if (!data.review) await notify?.()
    })
    pending = settleJsonQueue(result)
    return result
  }
  const record = (event: 'chat' | 'wake' | 'rest' | 'tool', data: Observation) => update(event, data)
  const observe = (event: 'chat' | 'wake' | 'rest' | 'tool', input?: Psyche, speakers?: Speakers, sent: Receipt[] = [], wake?: WakeResult, privateText?: string) =>
    update(event, { input, speakers, sent, wake, privateText })
  const delivered = (participation: Participation, audience: Speakers, text: string) =>
    update('read', { delivery: { participation, audience, text } })
  const recordWork = (work: Work, effort?: Psyche['load'] | Pick<Psyche, 'load' | 'interest' | 'sameInterest'>) =>
    update('read', { work, input: typeof effort === 'string' ? { load: effort } : effort })
  const recordTools = (succeeded: readonly string[], fulfill?: Psyche['fulfill']) =>
    update('tool', { succeeded, input: { fulfill } })
  const paused = async (person: string, action?: Psyche['contact']) => {
    const rhythm = (await read()).rhythm
    return !!rhythm && withheld(responses(rhythm), identity(rhythm, person), action)
  }
  const recordSent = (receipt: Receipt, action?: Psyche['contact']) =>
    update('read', { input: { contact: action }, sent: [receipt] })
  const outlook = async (windows: Speakers[]) => {
    const rhythm = recover((await read()).rhythm)
    const mind = currentMind()
    const local = windows.length === 1 && windows[0]?.[0]?.person === 'user' && !windows[0][0].room
    return { affect: rhythm.affect, ...innerView(rhythm, mind, local),
      ...(local && { goals: rhythm.goals, occasions: rhythm.occasions?.map(({ label }) => label),
        habits: rhythm.habits?.map(({ name }) => name), interestNames: interestsOf(rhythm.topics).map(i => i.topic) }),
      ...(mind.memory && mind.growth && { personalVoice: personalVoice(rhythm, rhythm.at) }),
      windows: windows.map((speakers, i) => ({ window: i + 1,
        ...(mind.memory && mind.growth && { voice: voiceView(rhythm, speakers, rhythm.at) }),
        pace: conversationPace(rhythm.affect, mind.network ? relationshipCost(rhythm.rapport, speakers, rhythm.at) : 1),
        speakers: perspective(rhythm, speakers, { social: mind.people }) })) }
  }
  const options: typeof choices = (rhythm, drive) => {
    if (accounts) rhythm.myQQ = accounts
    return choices(rhythm, drive)
  }
  return { read, update, options, emotion, saveMood, record, observe, paused, recordSent, recordTools, recordWork, delivered, outlook, context, status: (wakeId?: string, goalId?: string) => thoughtStatus(root, accounts, currentMind(), wakeId, goalId) }
}
