import type { Fact, PeopleUpdate } from '../../../shared/bots'
import type { Activity } from '../autonomy/decision'
import { expressionGuide } from '../evolution/feelings'
import { localTime } from '../perception/time'
import { readingDelay } from '../groups/runtime'
import { structured } from '../runtime/structured'

function stageNotes(...fields: [string, unknown][]) {
  const lines: string[] = []
  for (const [label, value] of fields) {
    for (const item of Array.isArray(value) ? value : [value]) {
      if (typeof item === 'string' && item.trim()) lines.push(`${label}：${item.trim()}`)
    }
  }
  return lines.join('\n')
}

type Perception = {
  time?: unknown; dialogue?: unknown; memoryIds?: unknown; discardMemoryIds?: unknown; waitSeconds?: number
}
function perceptionObject(text: string) {
  const raw = text.trim()
  const direct = structured<unknown>(raw)
  // Some providers wrap the final object in a Markdown block or a short introduction.
  const start = raw.indexOf('{'), end = raw.lastIndexOf('}')
  const body = direct ?? (start >= 0 && end > start && !raw.startsWith('[')
    ? structured<unknown>(raw.slice(start, end + 1)) : undefined)
  const object = Array.isArray(body) && body.length === 1 ? body[0] : body
  if (!object || typeof object !== 'object' || Array.isArray(object)) return
  const record = object as Record<string, unknown>
  const wrapped = record.understanding ?? record.perception ?? record.result
  if (wrapped && typeof wrapped === 'object' && !Array.isArray(wrapped) &&
      !('time' in record || 'dialogue' in record || 'memoryIds' in record)) return wrapped as Perception
  return record as Perception
}

function strings(value: unknown) {
  if (typeof value === 'string' && value.trim()) return [value.trim()]
  if (!Array.isArray(value)) return
  const items = value.flatMap(item => typeof item === 'string' && item.trim() ? [item.trim()] : [])
  return items.length || !value.length ? items : undefined
}

export function perceptionNotes(text: string, time: Date | string, memories: Fact[], custom: boolean, reading = false, seconds = false) {
  const data = perceptionObject(text)
  const waitSeconds = reading ? readingDelay(structured<Perception>(text.trim())?.waitSeconds) : undefined
  if (waitSeconds) return { output: `继续阅读 ${waitSeconds} 秒`, notes: '', selected: [], waitSeconds }
  const when = strings(data?.time), dialogue = strings(data?.dialogue), ids = strings(data?.memoryIds)
  const discard = strings(data?.discardMemoryIds)
  const selected = memories.filter(fact => ids?.includes(fact.id) && !discard?.includes(fact.id))
  if (custom) return { output: text, notes: text, selected, discard, waitSeconds }
  const notes = stageNotes(['时间线索', when], ['对话', dialogue])
  const formatError = when || dialogue || ids || discard ? undefined
    : !text.trim() ? '感知未返回文字，缺少 JSON 记录。'
    : !data ? '感知结果未解析出完整的 JSON 对象。'
    : '感知 JSON 需要 time、dialogue 或 memoryIds 字符串数组。收到字段：' + (Object.keys(data).join('、') || '空对象')
  const output = [`当前时间：${typeof time === 'string' ? time : localTime(time, seconds)}`, notes, ...selected.map(fact => `记忆 [${fact.id}]：${fact.content}`),
    discard?.length && '撤下记忆：' + discard.join('、')].filter(Boolean).join('\n')
  return { output, notes, selected, discard, formatError, waitSeconds }
}

export interface Decision {
  output: string; question?: string; reviewImages?: boolean; endTurn?: boolean; formatError?: string
  toolsOnly?: boolean; replySeq?: number | null; contacts?: PeopleUpdate; memoryRequest?: string; mood?: { emotion?: string; state?: string }
  psyche?: unknown; activity?: Activity
}

export function thinkingNotes(text: string, custom: boolean, wakeActive = false): Decision {
  const plan = structured<{ activity?: Activity; endTurn?: boolean; toolsOnly?: boolean; perceptionRequest?: string; reviewImages?: boolean; intent?: string; goal?: string; expression?: string; constraints?: string[]; steps?: string[]; questions?: string[]
    replySeq?: number | null; contacts?: PeopleUpdate; memoryRequest?: string; botStateUpdate?: Decision['mood']; psyche?: unknown }>(text)
  const endTurn = plan?.endTurn === true
  const question = typeof plan?.perceptionRequest === 'string' ? plan.perceptionRequest.trim() : ''
  if (!endTurn && question) return { output: '回查：' + question, question, reviewImages: plan?.reviewImages === true }
  const activity = wakeActive ? plan?.activity : undefined
  const output = endTurn ? '主动结束本轮' : custom
    ? plan?.psyche === undefined && activity === undefined ? text
      : JSON.stringify({ ...plan, psyche: undefined, ...(wakeActive && { activity: undefined }) })
    : stageNotes(['意图', plan?.intent], ['目标', plan?.goal], ['约束', plan?.constraints],
    ['执行指令', plan?.steps], ['表达方式', expressionGuide((plan?.psyche as { disclosure?: unknown } | undefined)?.disclosure)], ['表达方式', plan?.expression], ['待确认', plan?.questions])
  const hasPlan = typeof plan?.intent === 'string' || typeof plan?.goal === 'string'
    || [plan?.constraints, plan?.steps, plan?.questions].some(Array.isArray)
  const formatError = endTurn || custom || hasPlan || activity !== undefined || plan?.contacts || plan?.botStateUpdate || plan?.memoryRequest
    ? undefined : '思考结果缺少可用的 JSON 字段，已跳过本阶段的方案。'
  return { output, endTurn, ...(activity !== undefined && { activity }), ...(plan?.toolsOnly === true && { toolsOnly: true }),
    replySeq: plan?.replySeq, contacts: plan?.contacts, memoryRequest: plan?.memoryRequest, mood: plan?.botStateUpdate, psyche: plan?.psyche, formatError }
}

// Reuse the original turn and stage runner. Intermediate plans have no side effects.
export async function deliberate(signal: AbortSignal,
  perceive: (question: string, prior: string, selectedIds: string[], includeImages: boolean) => Promise<ReturnType<typeof perceptionNotes>>,
  decide: (notes: string, selected: Fact[]) => Promise<ReturnType<typeof thinkingNotes>>) {
  const selected = new Map<string, Fact>()
  const records: string[] = []
  let question = '', understanding = '', includeImages = true
  for (;;) {
    signal.throwIfAborted()
    const result = await perceive(question, understanding, [...selected.keys()], includeImages)
    signal.throwIfAborted()
    if (result.waitSeconds) return { waitSeconds: result.waitSeconds } as const
    const prefix = question ? '回查：' + question + '\n' : ''
    understanding += (records.length ? '\n' : '') + prefix + result.notes
    records.push(prefix + result.output)
    for (const id of result.discard ?? []) selected.delete(id)
    for (const fact of result.selected) selected.set(fact.id, fact)
    const plan = await decide(understanding, [...selected.values()])
    signal.throwIfAborted()
    if (!plan.question) return { plan, understanding, output: records.join('\n') } as const
    question = plan.question
    includeImages = plan.reviewImages === true
  }
}
