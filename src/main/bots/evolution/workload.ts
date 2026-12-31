import { chargeTime, hourlyCost, type Participation } from './social'
import type { Psyche } from '../thinking/psyche'
import { topicKey } from '../thinking/topic'
import { disposition, recoveryHours, type Affect } from './affect'
import { retention } from './decay'
import type { Rhythm } from './rhythm'

interface Interval { start: number; end: number }
export interface Work extends Interval { tools?: boolean; waits?: Interval[]; pending?: Participation }
const hour = 3_600_000
// Hourly energy expenditure and mental fatigue are independent.
const rates = {
  闲聊: [2, 2], 兴趣交流: [0, 1], 普通工作: [6, 6],
  深入思考: [10, 13], 复杂工作: [15, 17], 情绪冲突: [16, 21]
} as const
export type Load = keyof typeof rates
const bands = [[0.5, 0.5], [1, 0.8], [2, 1], [4, 1.3], [Infinity, 1.6]] as const

// Integrate each band's contribution with the same exponential recovery as
// affect(). Splitting an interval into many replies preserves the total.
function weightedHours(start: number, duration: number, halfLife: number) {
  let total = 0
  for (const [limit, multiplier] of bands) {
    if (limit <= start) continue
    const span = Math.min(limit - start, duration)
    const k = Math.LN2 / halfLife
    total = total * retention(span, halfLife) + multiplier * -Math.expm1(-k * span) / k
    duration -= span
    if (duration <= 0) break
    start = limit
  }
  return total
}

export function applyWork(rhythm: Rhythm & { affect: Affect }, work: Work, input: Psyche | undefined,
  event: string, mood: boolean, relationship = 1) {
  // Waits are registered in start order. Advance past their union once.
  let cursor = Math.max(work.start, rhythm.work?.end ?? work.start)
  if (cursor >= work.end) return
  const load = input?.load
  const kind = typeof load === 'string' && Object.hasOwn(rates, load) ? load
    : work.tools || event === 'wake' ? '普通工作' : event === 'thought' ? '深入思考' : '闲聊'
  const [energy, fatigue] = rates[kind]
  const topic = topicKey(input?.sameInterest || input?.interest)
  const interest = topic && rhythm.topics.find(t => topicKey(t.topic) === topic ||
    t.aliases?.some(alias => topicKey(alias) === topic))?.interest
  const engaged = kind === '兴趣交流' ? 1 : interest ? interest.strength / 100 : 0
  let stress = 0, pleasure = 0
  if (mood) for (const row of rhythm.feelings ?? []) {
    if (row.emotion === '紧张' || row.emotion === '生气' || row.emotion === '难过' || row.emotion === '失落')
      stress = Math.max(stress, row.intensity / 100)
    if (row.emotion === '开心' || row.emotion === '自豪' || row.emotion === '安心')
      pleasure = Math.max(pleasure, row.intensity / 100)
  }
  const stamina = disposition('energy', rhythm.resting)
  const sensitivity = disposition('fatigue', rhythm.resting)
  const cost = energy * (1 - stamina * 0.2) + stress * 3 - engaged * 2 - pleasure * 3
  const strain = fatigue * (1 + sensitivity * 0.2) * (1 - engaged * 0.25) + stress * 4
  // Group actions finish in a separate tool/read update after the chat decision.
  const talking = work.pending || (event === 'chat' && !input?.listening)
  const social = talking ? hourlyCost(rhythm.resting, fatigue, stress, engaged, pleasure, relationship) : 0
  const mind = rhythm.affect
  const charge = (end: number) => {
    if (end <= cursor) return
    const duration = (end - cursor) / hour
    const last = rhythm.work
    // Breaks halve the accumulated stretch every 15 minutes. Explicit rest resets it.
    const prior = last ? last.hours * retention((cursor - last.end) / hour, 0.25) : 0
    rhythm.work = { end, hours: Math.min(4, prior + duration) }
    const hours = (key: 'energy' | 'fatigue' | 'tolerance') => {
      const halfLife = recoveryHours(key, rhythm.resting)
      return weightedHours(prior, duration, halfLife) * retention(Math.max(0, rhythm.at - end) / hour, halfLife)
    }
    if (social) chargeTime(mind, hours('tolerance') * social, work.pending)
    mind.energy = Math.max(0, Math.min(100, mind.energy - hours('energy') * cost))
    mind.fatigue = Math.min(100, mind.fatigue + hours('fatigue') * strain)
  }
  for (const wait of work.waits ?? []) {
    if (wait.start >= work.end) break
    charge(wait.start)
    cursor = Math.max(cursor, wait.end)
  }
  charge(work.end)
}
