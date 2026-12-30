import { reflectionInterval } from '../autonomy/reflection-cycle'
import type { Cue } from '../autonomy/cues'
import { isDue } from '../autonomy/deadline'
import { localTime } from '../perception/time'
import { messageSource, topicKey, topicName } from '../thinking/topic'
import type { Rhythm } from './rhythm'
import { local } from './tempo'

interface Occasion {
  label: string
  date: string
  time: string
  repeat: 'once' | 'weekly' | 'monthly' | 'yearly'
  leadMinutes: number
  source: string
  reviewed?: number
}

export interface OccasionState { occasions?: Occasion[] }

export const occasionPrompt = [
  '仅据本轮软件私聊中用户本人明确给出的约定、生日、纪念日或周期节点，按需填 psyche.occasion。示例、转述、推测、已交给明确唤醒计划的事项跳过。节点只供到时思考，精确定时任务沿原计划工具处理。',
  '新增或改期用 {operation:"set",label:"沿用原事项名，含人物",date:"YYYY-MM-DD",time:"HH:mm",repeat:"once/weekly/monthly/yearly",quote:"逐字引用本轮相关用户原文"}。本机公历，填首次或下次有效日期，缺时间默认 09:00；有明确提前准备需求可填 leadMinutes（提前分钟）。',
  '取消用 {operation:"cancel",label,quote}。日期或依据有疑问可回查感知，仍不确定就省略。'
].join(' ')

export function noteOccasion(rhythm: Rhythm, proposal: unknown, evidenceId: string, privateText: string): void {
  const input = (proposal ?? {}) as Partial<Occasion> & { operation?: string; quote?: string }
  const label = topicName(input.label), quote = input.quote
  if (!label || !evidenceId || typeof quote !== 'string' || !quote.trim() || !privateText.includes(quote)) return
  const rows = rhythm.occasions ?? []
  const prior = rows.find(row => topicKey(row.label) === topicKey(label))
  if (input.operation === 'cancel') {
    if (prior) rhythm.occasions = rows.filter(row => row !== prior)
    return
  }
  const { date, time = '09:00', repeat = 'once', leadMinutes = 0 } = input
  if (input.operation !== 'set' || typeof date !== 'string' || !/^[1-9]\d{3}-\d\d-\d\d$/.test(date) ||
    typeof time !== 'string' || !/^([01]\d|2[0-3]):[0-5]\d$/.test(time) ||
    !['once', 'weekly', 'monthly', 'yearly'].includes(repeat) || !Number.isSafeInteger(leadMinutes) || leadMinutes < 0) return
  const day = new Date(date)
  if (Number.isNaN(day.getTime()) || day.toISOString().slice(0, 10) !== date) return
  const source = messageSource(evidenceId)
  if (prior?.source === source) return
  const row = { label, date, time, repeat, leadMinutes, source }
  if (prior?.date === date && prior.time === time && prior.repeat === repeat && prior.leadMinutes === leadMinutes) return
  rhythm.occasions = [...rows.filter(item => item !== prior), row]
}

// Match tempo's calendar-day numbers. Rebuild from the anchor to skip missing dates without drifting.
const dayMs = 86_400_000
function nextDate(row: Occasion, today: number) {
  const start = new Date(row.date)
  const from = Math.max(today, (row.reviewed ?? today - 1) + 1) * dayMs
  if (+start >= from) return start
  if (row.repeat === 'once') return
  if (row.repeat === 'weekly') {
    const week = 7 * dayMs
    return new Date(+start + Math.ceil((from - +start) / week) * week)
  }
  const cursor = new Date(from), day = start.getUTCDate()
  const month = row.repeat === 'monthly' ? cursor.getUTCMonth() : start.getUTCMonth()
  const step = row.repeat === 'monthly' ? 1 : 12
  for (let m = month; ; m += step) {
    const date = new Date(Date.UTC(cursor.getUTCFullYear(), m, day))
    if (date.getUTCDate() === day && +date >= from) return date
  }
}

function occasionKey(row: Occasion, due: Date) {
  return JSON.stringify([row.source, row.label, +due])
}

export function occasionCues(rhythm: Rhythm, now: number): Cue[] {
  // Let a late-night cue survive the minimum spacing between consecutive thoughts.
  const { day } = local(now)
  const earliest = local(now - reflectionInterval).day
  return (rhythm.occasions ?? []).flatMap(row => {
    const key = topicKey(row.label)
    if (rhythm.goals?.some(g => g.scheduled && topicKey(g.intent) === key) ||
      rhythm.topics.some(t => t.motives.some(m => m.scheduled &&
        (topicKey(m.localName) === key || topicKey(t.topic) === key || t.aliases?.some(a => topicKey(a) === key))))) return []
    const carry = earliest < day && nextDate(row, earliest)
    const date = carry && +new Date(`${carry.toISOString().slice(0, 10)}T${row.time}`) >= now - reflectionInterval
      ? carry : nextDate(row, day)
    if (!date) return []
    const due = new Date(`${date.toISOString().slice(0, 10)}T${row.time}`)
    const at = +due - row.leadMinutes * 60_000
    return [{ kind: 'occasion' as const, key: occasionKey(row, due), at, strength: 100,
      label: `${isDue(+due, now) ? '到期' : '临近'}：${row.label}（${localTime(due)}）` }]
  })
}

export function reviewOccasion(rhythm: Rhythm, cue: Cue): void {
  if (cue.kind !== 'occasion' || !rhythm.occasions) return
  rhythm.occasions = rhythm.occasions.map(row => {
    const due = new Date(cue.at + row.leadMinutes * 60_000)
    if (occasionKey(row, due) !== cue.key) return row
    const { day } = local(+due)
    return { ...row, reviewed: Math.max(row.reviewed ?? day, day) }
  })
}
