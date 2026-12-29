const day = 86_400_000
const changes = { 拒绝: -1, 暂缓: -0.35, 欢迎: 0.25, 主动延续: 0.45, 恢复: 0 } as const
type Reaction = keyof typeof changes
interface Action {
  person: string; topic: string; behavior: string; id: string; at: number
  signal: Reaction | '待回应'; score: number; replies: string[]
}
export type FeedbackState = Action[]

export const feedbackPrompt = '仅当本轮发言人明确回应了所列主动行为，才给出 psyche.feedback: {"id":"对应行动原始 id","signal":"欢迎"}。按上下文判断：明确赞同为欢迎，对方主动接续该话题为主动延续，眼下不便为暂缓，明确要求停止为拒绝，明确同意重新开始才是恢复。礼貌应答、无关新话题、旁人表态或证据不足均省略；沉默由系统计时。沿用同义话题和行为的已有名称，反馈只影响主动倾向。'

function current(row: Action, now: number) {
  const age = Math.max(0, now - row.at) / day
  const signal = row.signal === '待回应' && age >= 1 ? '沉默' : row.signal
  const blocked = signal === '拒绝' || signal === '待回应' || (signal === '暂缓' && age < 1)
  // Silence is weak evidence, applied once when the pending action ages out.
  const score = row.score * 0.5 ** (age / 14) - (signal === '沉默' ? 0.12 * 0.5 ** ((age - 1) / 7) : 0)
  return { signal, score: Math.max(-1, score), blocked } as const
}

export function feedbackFor(state: FeedbackState | undefined, person: string, now = Date.now()) {
  return (state ?? []).filter(row => row.person === person).map(row => ({
    person, topic: row.topic, behavior: row.behavior, id: row.id, at: row.at, ...current(row, now)
  }))
}

export function recordAction(state: FeedbackState = [], person: string, topic: string, behavior: string, id: string, at: number): FeedbackState {
  topic = topic.trim()
  behavior = behavior.trim()
  if (!person || !topic || !behavior || !id || state.some(row => row.person === person && row.id === id)) return state
  const prior = state.find(row => row.person === person && row.topic === topic && row.behavior === behavior)
  if (prior && (at <= prior.at || prior.signal === '拒绝')) return state
  const score = prior ? current(prior, at).score : 0
  return [{ person, topic, behavior, id, at, score, signal: '待回应', replies: [] }, ...state.filter(row => row !== prior)]
}

export function learnFeedback(state: FeedbackState | undefined, person: string, replyId: string, feedback: unknown, at: number): FeedbackState | undefined {
  if (!state || !replyId || !feedback || typeof feedback !== 'object') return state
  const { id, signal } = feedback as { id?: string; signal?: Reaction }
  if (!signal || typeof signal !== 'string' || !Object.hasOwn(changes, signal)) return state
  const row = state.find(item => item.person === person && item.id === id)
  if (!row || at <= row.at || state.some(item => item.person === person && item.replies.includes(replyId))) return state
  const stopped = row.signal === '拒绝' || row.signal === '暂缓'
  if (stopped ? signal !== '恢复' && signal !== '拒绝' : signal === '恢复') return state
  if (changes[signal] > 0 && row.signal !== '待回应' && !(row.signal === '欢迎' && signal === '主动延续')) return state
  const prior = current(row, at).score, delta = changes[signal]
  const score = delta < 0 ? Math.max(-1, Math.min(0, prior) + delta) : delta === 0 ? 0 : Math.min(1, prior + delta)
  return [{ ...row, at, signal, score, replies: [...row.replies, replyId] }, ...state.filter(item => item !== row)]
}
