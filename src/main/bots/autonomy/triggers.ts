import type { Urge } from '../thinking/motives'
import type { Rhythm } from '../evolution/rhythm'
import { opportunities, type Cue, type PersonalCue } from './cues'
import { compareDeadline, isDue } from './deadline'
import { eventCues } from './events'
import { goalCues } from './goal-schedule'
import { needCandidates } from './needs'

const names = { goal: '长期目标', event: '事件', need: '心理需求', feeling: '情绪积压',
  longing: '人物思念', habit: '行为习惯', occasion: '时间节点' }
const personal = (cue: Cue): cue is Cue & { kind: PersonalCue } =>
  cue.kind !== 'goal' && cue.kind !== 'need' && cue.kind !== 'event'

// Topic selection follows recall. These motives join the decision without arming a new timer.
export function thoughtMotives(triggers: ReturnType<typeof thoughtTriggers>, thread?: Urge,
  interest?: { topic: string; strength: number }) {
  const topics = []
  if (thread && !thread.scheduled) topics.push({ kind: 'thread', label: thread.topic, strength: Math.round(thread.strength) })
  if (interest) topics.push({ kind: 'interest', label: interest.topic, strength: Math.round(interest.strength) })
  return [...triggers.motives, ...topics.sort((a, b) => b.strength - a.strength)]
}

// Timing uses the earliest eligible instant. Rank only already-due motives;
// overdue time adds one point per minute, so weaker signals catch up.
export function thoughtTriggers(saved?: Rhythm, now = Date.now(), people = true, mood = true) {
  const pool: Cue[] = saved ? [
    ...opportunities(saved, now, people, mood), ...eventCues(saved), ...goalCues(saved),
    ...needCandidates(saved, now).map(({ axis, at, reason, strength }): Cue =>
      ({ kind: 'need', key: axis, at, strength, label: reason }))
  ] : []
  let dueAt: number | undefined
  for (const { at } of pool) if (dueAt === undefined || at < dueAt) dueAt = at
  const score = (cue: Cue) => cue.strength + (now - cue.at) / 60_000
  const ready = pool.filter(cue => isDue(cue.at, now)).sort((a, b) =>
    a.kind === 'goal' || b.kind === 'goal' ? compareDeadline(a, b) : score(b) - score(a) || compareDeadline(a, b))
  const goal = ready.find(cue => cue.kind === 'goal')
  const due = goal && saved?.goals?.find(row => row.id === goal.key)
  const cues = ready.filter(personal)
  const labels = (kind: Cue['kind']) => ready.filter(cue => cue.kind === kind).map(cue => cue.label).join('、') || undefined
  const events = labels('event'), need = labels('need')
  const lead = ready[0]
  const source = [...new Set(ready.map(cue => cue.kind === 'event' ? '事件：' + events : names[cue.kind]))].join('、')
  const direction = lead && (lead.kind === 'goal' ? '复查长期目标' : lead.kind === 'event' ? '回顾近期变化'
    : lead.kind === 'need' ? lead.label : names[lead.kind])
  const motives = ready.filter(item => item.kind !== 'goal' || item === goal)
    .map(({ kind, label, strength, at }) => ({ kind, label, strength: Math.round(strength), waitingMinutes: Math.floor((now - at) / 60_000) }))
  const longing = cues.reduce((max, cue) => cue.kind === 'longing' ? Math.max(max, cue.strength) : max, 0)
  return { dueAt, due, cues, need, events, direction, source, motives, longing }
}
