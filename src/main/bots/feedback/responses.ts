import { retention } from '../evolution/decay'
import type { Receipt } from './audience'
import { assessResponse, forecast, type Expectation, type Forecast } from './deviation'

export { forecast, type Expectation, type Forecast } from './deviation'

const day = 86_400_000
const changes = { 拒绝: -1, 暂缓: -0.35, 欢迎: 0.25, 主动延续: 0.45, 恢复: 0 } as const
type Reaction = keyof typeof changes
interface Action extends Forecast {
  comparison?: ReturnType<typeof assessResponse>
  room?: string; person: string; topic: string; behavior: string; id: string; at: number
  signal: Reaction | '待回应'; score: number; replies: string[]
}
export type FeedbackState = Action[]

type Contact = Pick<Receipt, 'room' | 'person'> & Pick<Action, 'topic' | 'behavior'>
export function sameContact(a: Contact, b: Contact) {
  return a.person === b.person && a.room === b.room && a.topic === b.topic && a.behavior === b.behavior
}

export function registerDelivery(state: FeedbackState | undefined, sent: Receipt & Contact & Forecast, person: string) {
  return recordAction(state, person, sent.topic, sent.behavior, sent.id, sent.at, sent.room, sent.expected)
}

export const feedbackPrompt = '仅当本轮发言人明确回应了所列主动行为，才给出 psyche.feedback: {"id":"对应行动原始 id","signal":"欢迎"}。按上下文判断：明确赞同为欢迎，对方主动接续该话题为主动延续，眼下不便为暂缓，明确要求停止为拒绝，明确同意重新开始才是恢复。礼貌应答、无关新话题、旁人表态或证据不足均省略；沉默由系统计时。沿用同义话题和行为的已有名称，反馈用于校准预期与主动倾向。'

// Keep the original deadline even after the scheduler observes silence.
export function contactLimit(row: Action) {
  if (row.signal === '拒绝') return Infinity
  if (row.signal === '待回应' || row.signal === '暂缓') return row.at + day
}

function current(row: Action, now: number) {
  const age = Math.max(0, now - row.at) / day
  const until = contactLimit(row)
  const blocked = until !== undefined && now < until
  const signal = row.signal === '待回应' && !blocked ? '沉默' : row.signal
  // Silence is weak evidence, applied once when the pending action ages out.
  const score = row.score * retention(age, 14) - (signal === '沉默' ? 0.12 * retention(age - 1, 7) : 0)
  return { signal, score: Math.max(-1, score), blocked } as const
}

export function reception(state: FeedbackState = [], now: number) {
  // Waiting for a reply is neutral. Old interactions lose influence over time.
  return Math.tanh(state.reduce((sum, row) => sum + current(row, now).score, 0) / 3)
}

export function feedbackFor(state: FeedbackState | undefined, person?: string, now = Date.now()) {
  return (state ?? []).filter(row => !person || row.person === person).map(row => ({
    person: row.person, topic: row.topic, behavior: row.behavior, id: row.id, at: row.at, ...current(row, now)
  }))
}

export function recordAction(state: FeedbackState = [], person: string, topic: string, behavior: string, id: string, at: number, room?: string, expected?: Expectation): FeedbackState {
  topic = topic.trim()
  behavior = behavior.trim()
  if (!person || !topic || !behavior || !id || state.some(row => row.person === person && row.id === id)) return state
  const contact = { person, room, topic, behavior }
  const prior = state.find(row => sameContact(row, contact))
  if (prior && at <= prior.at) return state
  const previous = prior && current(prior, at)
  if (prior && previous?.blocked && previous.signal !== '待回应') {
    return [{ ...prior, id }, ...state.filter(row => row !== prior)]
  }
  const score = previous?.score ?? 0
  return [{ ...contact, ...forecast(expected), id, at, score, signal: '待回应', replies: [] }, ...state.filter(row => row !== prior)]
}

export function learnFeedback(state: FeedbackState | undefined, person: string, replyId: string, feedback: unknown, at: number, compare = true): FeedbackState | undefined {
  if (!state || !replyId || !feedback || typeof feedback !== 'object') return state
  const { id, signal } = feedback as { id?: string; signal?: Reaction }
  if (!signal || typeof signal !== 'string' || !Object.hasOwn(changes, signal)) return state
  const row = state.find(item => item.person === person && item.id === id)
  if (!row || at <= row.at || state.some(item => item.person === person && item.replies.includes(replyId))) return state
  const stopped = row.signal === '拒绝' || row.signal === '暂缓'
  if (stopped ? signal !== '恢复' && signal !== '拒绝' : signal === '恢复') return state
  if (changes[signal] > 0 && row.signal !== '待回应' && !(row.signal === '欢迎' && signal === '主动延续')) return state
  // Only the first attributed reaction settles the prediction for this delivery.
  const comparison = compare && row.signal === '待回应' ? assessResponse(row.expected, signal) : undefined
  const prior = current(row, at).score
  const delta = changes[signal] * (1 + (comparison?.gap ?? 0) * Math.sign(changes[signal]) * 0.5)
  const score = delta < 0 ? Math.max(-1, Math.min(0, prior) + delta) : delta === 0 ? 0 : Math.min(1, prior + delta)
  return [{ ...row, ...(comparison && { comparison }), at, signal, score, replies: [...row.replies, replyId] }, ...state.filter(item => item !== row)]
}
