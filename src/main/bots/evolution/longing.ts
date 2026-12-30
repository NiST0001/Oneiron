import type { Cue } from '../autonomy/cues'
import type { Receipt, Speaker } from '../feedback/audience'
import { contactLimit, reception } from '../feedback/responses'
import { longingStrength } from '../thinking/social-drive'
import { identity } from '../thinking/identity'
import { urgesOf } from '../thinking/topic-state'
import { retention } from './decay'
import type { Rhythm } from './rhythm'

const day = 86_400_000
interface Encounter {
  person: string; room?: string; replyId: string; last: number; frequency: number; due?: number; deferUntil?: number | null
}
export interface LongingState { longing?: Encounter[] }

const opportunity = (row: Encounter) => JSON.stringify([row.person, row.room, row.replyId])

export function noteLonging(rhythm: Rhythm, speakers: Speaker[], sent: Receipt[]): void {
  if (!speakers.length && !sent.length) return
  const rows = [...(rhythm.longing ?? [])]
  const urges = urgesOf(rhythm.topics)
  for (const { person, room, replyId, at = rhythm.at } of speakers) {
    const same = (row: { person?: string; room?: string }) => row.person === person && row.room === room
    const index = rows.findIndex(same), prior = rows[index]
    if (!replyId || (prior && (prior.replyId === replyId || prior.last >= at))) continue
    // Count time together, not message volume. A burst contributes at most its fraction of a day.
    const days = prior ? (at - prior.last) / day : 0
    const frequency = prior ? prior.frequency * retention(days, 14) + Math.min(1, days) : 1
    const concern = urges.find(item => same(item) && !item.scheduled)?.strength ?? 0
    const warmth = reception(rhythm.responses?.filter(same), at)
    const row: Encounter = { person, room, replyId, last: at, frequency }
    // Freeze this encounter's deadline so fading evidence cannot move an outstanding reminder.
    if (frequency >= 1.5 || concern || warmth > 0) {
      const delay = 7 * (1 - warmth * 0.5) / (frequency * (1 + concern / 100))
      row.due = at + Math.round(day * Math.max(1, delay))
    }
    if (index < 0) rows.push(row)
    else rows[index] = row
  }
  for (const receipt of sent) {
    const index = rows.findIndex(row => row.person === receipt.person && row.room === receipt.room)
    const row = rows[index]
    if (row && receipt.at >= row.last) rows[index] = { ...row, due: undefined }
  }
  if (rows.length) rhythm.longing = rows
}

function limits(rhythm: Rhythm) {
  const blocked = new Map<string, number>()
  for (const row of rhythm.responses ?? []) {
    const until = contactLimit(row)
    if (until === undefined) continue
    const person = identity(rhythm, row.person)
    blocked.set(person, Math.max(blocked.get(person) ?? 0, until))
  }
  return blocked
}

// Cold scheduling uses only the derived pause, not the user's account directory.
export function projectContactLimits(rhythm: Rhythm) {
  if (!rhythm.longing?.length) return
  const blocked = limits(rhythm)
  for (const row of rhythm.longing) {
    const until = blocked.get(identity(rhythm, row.person))
    row.deferUntil = until === Infinity ? null : until
  }
}

export function longingCues(rhythm: Rhythm, _now: number) {
  if (!rhythm.longing?.length) return []
  const blocked = limits(rhythm)
  return rhythm.longing.flatMap(row => {
    if (row.due === undefined) return []
    const prior = rhythm.myQQ ? 0 : row.deferUntil === null ? Infinity : row.deferUntil ?? 0
    const at = Math.max(row.due, prior, blocked.get(identity(rhythm, row.person)) ?? 0)
    if (at === Infinity) return []
    const source = row.room ? `${row.person}（原聊天 ${row.room}）` : '本机私聊用户'
    return [{ kind: 'longing' as const, key: opportunity(row), at, strength: longingStrength(row.due - row.last),
      label: `有些想念${source}，可只在心里回想` }]
  })
}

export function reviewLonging(rhythm: Rhythm, cue: Cue): void {
  if (cue.kind !== 'longing' || !rhythm.longing) return
  rhythm.longing = rhythm.longing.map(row => opportunity(row) === cue.key ? { ...row, due: undefined } : row)
}
