import { feedbackFor } from '../feedback/responses'
import type { Rhythm } from './rhythm'

const hour = 3_600_000
export interface TempoState {
  activity?: { day: number; hours: number[] }[]
  lastEffort?: number
}

// Calendar dates keep local midnight and repeated DST hours on the same footing.
function local(at: number) {
  const date = new Date(at)
  return { day: Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / (24 * hour), slot: date.getHours() }
}

// A burst of messages contributes once per hour. Background timers never teach themselves a schedule.
export function noteConversation({ activity = [], at }: Rhythm) {
  const { day, slot } = local(at)
  const hours = activity.find(row => row.day === day)?.hours ?? []
  return [{ day, hours: hours.includes(slot) ? hours : [...hours, slot] },
    ...activity.filter(row => row.day !== day && day - row.day < 28)]
}

function routine({ activity = [], at }: Rhythm) {
  const { day, slot } = local(at)
  let days = 0, support = 0, weight = 0
  for (const row of activity) {
    const age = day - row.day
    if (age < 0 || age >= 28) continue
    const recent = 0.5 ** (age / 14)
    const near = row.hours.some(h => Math.min(Math.abs(slot - h), 24 - Math.abs(slot - h)) <= 1)
    weight += recent
    if (near) support += recent
    days++
  }
  // Two distinct days before any bias. Sparse and stale samples regress toward neutral.
  return days < 2 ? 0 : Math.round(100 * (2 * support - weight) / (weight + 3))
}

export function tempo(rhythm: Rhythm) {
  const { at, lastEffort, affect } = rhythm
  const pending = feedbackFor(rhythm.responses, undefined, at).find(row => row.signal === '待回应')
  const waiting = pending && pending.at >= (lastEffort ?? 0)
  const since = waiting ? pending.at : lastEffort
  const elapsed = since == null ? 0 : Math.max(0, at - since) / hour
  // Only the first stretch is distorted. Long idle gaps stay close to clock time.
  const focus = Math.max(0, ((affect?.focus ?? 65) - 65) / 35)
  const distortion = waiting ? 0.45 : focus ? -0.2 - 0.4 * focus : 0
  const felt = elapsed + distortion * (1 - Math.exp(-elapsed))
  const flow = since == null || elapsed >= 3 ? '平常' : waiting ? '等待' : focus > 0 ? '专注' : '平常'
  const saturation = rhythm.topics.flatMap(row => row.saturation && row.saturation >= 1
    ? [{ topic: row.topic, freshness: Math.round(100 - row.saturation) }] : [])
  const preference = routine(rhythm)
  const timing = preference / 100 + (felt - elapsed) * Math.exp(-elapsed / 2)
  return { routine: preference, timing, flow, saturation, ...(since != null && {
    elapsedMinutes: Math.round(elapsed * 60), feltMinutes: Math.round(felt * 60) }) }
}
