import { join } from 'node:path'
import { toolMind, type Mind, type BotChannel, type Fact, type WakePlan } from '../../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../../atomic-json-file'
import type { Receipt } from '../feedback/audience'
import { absorb, choices, contact, identity, perspective, rememberAccounts, responses, withheld, type Psyche, type Speakers } from '../thinking/psyche'
import type { cognitionContext } from '../cognition/store'
import { importTopics, interestsOf, type LegacyTopics } from '../thinking/topic-state'
import type { TopicEvidence } from '../thinking/topic'
import { reconcile, type WakeResult } from '../thinking/motives'
import { readJson } from '../repository'
import { recover, tempo, type Rhythm } from './rhythm'
import { reconcileGoals, reviseGoal, settleGoal } from './goals'
import { dissonanceContext } from './dissonance'
import { feelingView } from './feelings'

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
    const schedule = await readJson<{ plans: WakePlan[] } | null>(join(root, 'wakeup.json'), null)
    if (schedule) reconcileGoals(rhythm, schedule.plans, Date.now())
    if (schedule && scheduled.some(m => !schedule.plans.some(p => p.id === m.scheduled))) {
      // Apply elapsed time while the old plan is still attached. Cancellation resumes decay from here.
      rhythm = recover(rhythm)
      reconcile(rhythm.topics.flatMap(row => row.motives), schedule.plans)
    }
  }
  return { ...state, rhythm }
}

export async function thoughtStatus(root: string, accounts?: string[] | null, mind?: Mind, wakeId?: string) {
  const { rhythm, thoughts, lastReviewAt, lastMessageAt } = await readReflection(root)
  if (rhythm && accounts) rhythm.myQQ = accounts
  const current = recover(rhythm)
  return { thoughts, lastReviewAt, lastMessageAt, ...choices(current),
    ...(wakeId && { activeGoal: current.goals?.find(goal => goal.scheduled === wakeId) }), ...(mind && { inner: innerView(current, mind, true) }) }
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

export function reflectionState(root: string, call: BotChannel, currentMind = () => toolMind) {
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
  const update = (event: Parameters<typeof absorb>[1], data: {
    mind?: Mind; input?: Psyche; speakers?: Speakers; sent?: Receipt[]; wake?: WakeResult; privateText?: string; interest?: TopicEvidence
  }, apply?: (state: Reflection, rhythm: Rhythm) => void) => {
    const mind = data.mind ?? currentMind()
    const result = pending.then(async () => {
      const state = await read()
      const { input, speakers, wake, privateText, sent, interest } = data
      const rhythm = absorb(state.rhythm, event, input, speakers, wake, interest, { ...mind, social: mind.people })
      if (event === 'chat' && privateText !== undefined && speakers?.[0]?.replyId) reviseGoal(rhythm, input?.goal, rhythm.at)
      if (wake) settleGoal(rhythm, wake, rhythm.at)
      state.rhythm = rhythm
      if (privateText) rememberAccounts(rhythm, input?.myQQ, privateText)
      apply?.(state, rhythm)
      for (const receipt of sent ?? []) contact(rhythm, receipt, input?.contact, mind.people)
      const ids = state.rhythm.myQQ
      if (ids && ids !== accounts) {
        const saved = await call({ action: 'user.accounts', accounts: ids })
        if (Array.isArray(saved)) accounts = saved
      }
      if (accounts) delete state.rhythm.myQQ
      await writeAtomicJson(join(root, 'reflection.json'), state)
    })
    pending = settleJsonQueue(result)
    return result
  }
  const observe = (event: 'chat' | 'wake' | 'rest' | 'tool', input?: Psyche, speakers?: Speakers, sent: Receipt[] = [], wake?: WakeResult, privateText?: string) =>
    update(event, { input, speakers, sent, wake, privateText })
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
      ...(local && { goals: rhythm.goals, interestNames: interestsOf(rhythm.topics).map(i => i.topic) }),
      windows: windows.map((speakers, i) => ({ window: i + 1, speakers: perspective(rhythm, speakers, { social: mind.people }) })) }
  }
  const options: typeof choices = (rhythm, drive) => {
    if (accounts) rhythm.myQQ = accounts
    return choices(rhythm, drive)
  }
  return { read, update, options, emotion, saveMood, observe, paused, recordSent, outlook, context, status: (wakeId?: string) => thoughtStatus(root, accounts, currentMind(), wakeId) }
}
