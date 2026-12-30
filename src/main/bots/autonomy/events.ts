import type { Mind } from '../../../shared/bots'
import type { Cue } from './cues'
import type { Rhythm } from '../evolution/rhythm'
import { established, isMemorySource } from '../thinking/topic'

// Give related turns a chance to arrive. The scheduler applies the shared minimum interval.
const delayMinutes = { 回应落差: 3, 认知冲突: 5, 执行差距: 5, 新挂念: 10, 兴趣形成: 15 }
type Reason = keyof typeof delayMinutes
type Pending = { reason: Reason; at: number; latest: number; count: number }
export interface EventState { events?: Pending[] }

function conversationChanges(previous: Rhythm | undefined, next: Rhythm, mind: Mind, changes: Set<Reason>) {
  const topics = new Map(previous?.topics.map(row => [row.topic, row]))
  for (const row of next.topics) {
    const prior = topics.get(row.topic)
    if (row.interest && established(row.interest) && !(prior?.interest && established(prior.interest)) &&
      row.interest.sources.some(id => !isMemorySource(id) && !prior?.interest?.sources.includes(id))) changes.add('兴趣形成')
    if (row.motives.some(m => !m.scheduled && m.sources?.some(id => !isMemorySource(id)) &&
      !prior?.motives.some(old => old.kind === m.kind && old.person === m.person && old.room === m.room))) changes.add('新挂念')
  }
  // A prediction settles once, even if further replies refine the same delivery.
  if (!mind.people || next.responses === previous?.responses) return
  if (next.responses?.some(row => row.comparison?.gap && row.replies.length &&
    !previous?.responses?.some(old => old.person === row.person && old.replies[0] === row.replies[0]))) changes.add('回应落差')
}

export function recordEvents(previous: Rhythm | undefined, next: Rhythm,
  event: 'chat' | 'wake' | 'tool' | 'rest' | 'thought' | 'read', mind: Mind): void {
  if (event !== 'chat' && event !== 'wake') return
  const changes = new Set<Reason>()
  if (event === 'chat') conversationChanges(previous, next, mind, changes)
  if ((mind.awareness || mind.values) && next.dissonance?.some(row => row.status === '待自省' && row.at === next.at &&
    !previous?.dissonance?.some(old => old.status === '待自省' && old.expected === row.expected && old.actual === row.actual))) changes.add('认知冲突')
  if (event === 'wake' && next.goals?.some(goal => goal.updatedAt === next.at && goal.outcome === 'completed' &&
    goal.assessment && (!goal.assessment.met || goal.assessment.effective === false))) changes.add('执行差距')
  if (!changes.size) return
  const pending = new Map(next.events?.map(item => [item.reason, item]))
  for (const reason of changes) {
    const prior = pending.get(reason), latest = next.at + delayMinutes[reason] * 60_000
    pending.set(reason, { reason, at: prior?.at ?? latest, latest, count: (prior?.count ?? 0) + 1 })
  }
  next.events = [...pending.values()]
}

export function eventCues(rhythm: Rhythm): Cue[] {
  return (rhythm.events ?? []).map(({ reason, at, count }) => ({
    kind: 'event', key: reason, label: reason, at, strength: 100 * count / (count + 1)
  }))
}

export function eventDeadline(rhythm: Rhythm) {
  const cues = eventCues(rhythm)
  if (!cues.length) return
  const at = Math.min(...cues.map(item => item.at))
  return { at, reason: cues.filter(item => item.at <= Math.max(at, rhythm.at)).map(item => item.label).join('、') }
}

export function consumeEvents(current: Rhythm, observed: Rhythm): void {
  if (!current.events) return
  // Model calls run outside the state queue. Preserve even same-millisecond arrivals.
  const events = current.events.flatMap(item => {
    const seen = observed.events?.find(old => old.reason === item.reason && old.at <= observed.at)
    if (!seen) return [item]
    const count = item.count - seen.count
    return count > 0 ? [{ ...item, at: item.latest, count }] : []
  })
  if (events.length) current.events = events
  else delete current.events
}
