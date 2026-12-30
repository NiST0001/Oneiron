import type { Cue } from '../autonomy/cues'
import { topicKey, topicName } from '../thinking/topic'
import type { Rhythm } from './rhythm'
import { activityDays, local, slotStats } from './tempo'

type Sample = { day: number; slot: number; id: string }
type Habit = { name: string; samples: Sample[]; reviewed?: number }
export interface HabitState { habits?: Habit[] }

export const habitPrompt = '可选 psyche.habit：仅在软件私聊中用户本轮明确参与共同活动，或自主行动本轮决定实际开展可重复的活动时，写一个具体的短行为名，如「一起复盘今日进展」。同类行为沿用原名，时间由系统记录。单纯提及、回想、将来计划、泛泛聊天和工具名均省略。习惯只供参考，仍可选择静默。'

// The caller supplies the actual private message or successful action receipt.
export function noteHabit(rhythm: Rhythm, habit: unknown, evidenceId: string, at = rhythm.at): void {
  if (typeof habit !== 'string' || !evidenceId) return
  const name = topicName(habit)
  if (!name) return
  const { day, slot } = local(at)
  const rows = rhythm.habits ?? []
  if (rows.some(row => row.samples.some(sample => sample.id === evidenceId))) return
  const previous = rows.find(row => topicKey(row.name) === topicKey(name))
  // A burst counts once. Acting on today's cue satisfies it without teaching the clock to repeat itself.
  if ((previous?.reviewed === day && evidenceId.startsWith('wake:')) || previous?.samples.some(sample => sample.day === day)) return
  const updated = { ...previous, name: previous?.name ?? name,
    samples: [{ day, slot, id: evidenceId }, ...(previous?.samples ?? [])] }
  rhythm.habits = [updated, ...rows.filter(row => row !== previous)]
    .map(row => ({ ...row, samples: row.samples.filter(sample => day - sample.day < activityDays) }))
    .filter(row => row.samples.length)
}

const weekend = (day: number) => [0, 6].includes(new Date(day * 86_400_000).getUTCDay())
const opportunity = (row: Habit, day: number) => `habit:${day}:${topicKey(row.name)}`

// As in tempo, nearby hours support each other and evidence loses half its weight in two weeks.
function usualHour(row: Habit, day: number) {
  const off = weekend(day)
  const samples = row.samples.filter(s => s.day < day && day - s.day < activityDays && weekend(s.day) === off)
  let best = 0, hour: number | undefined
  for (const slot of new Set(samples.map(s => s.slot))) {
    const { matches, support, sum } = slotStats(samples, day, slot)
    if (matches >= 3 && support > best) {
      best = support
      hour = Math.round(sum / matches)
    }
  }
  return best >= 1.7 && hour !== undefined ? { hour, strength: 100 * best / (best + 1.7) } : undefined
}

export function habitCues(rhythm: Rhythm, now: number): Cue[] {
  const cues: Cue[] = [], today = new Date(now)
  const { day, slot } = local(now)
  for (const row of rhythm.habits ?? []) {
    for (let offset = 0; offset <= 7; offset++) {
      const target = day + offset
      if (row.reviewed === target || row.samples.some(s => s.day === target)) continue
      const usual = usualHour(row, target)
      if (!usual || (!offset && slot > usual.hour)) continue
      const { hour, strength } = usual
      const at = new Date(today.getFullYear(), today.getMonth(), today.getDate() + offset, hour)
      if (at.getHours() !== hour) continue // Skipped local hour at a DST transition.
      cues.push({ kind: 'habit', key: opportunity(row, target), at: at.getTime(), strength,
        label: `${weekend(target) ? '周末' : '工作日'}${hour}点左右常做：${row.name}` })
      break
    }
  }
  return cues
}

export function reviewHabit(rhythm: Rhythm, cue: Cue): void {
  const { day } = local(cue.at)
  const row = rhythm.habits?.find(item => opportunity(item, day) === cue.key)
  if (row) row.reviewed = Math.max(row.reviewed ?? day, day)
}
