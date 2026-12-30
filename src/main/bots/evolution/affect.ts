import { retention } from './decay'

const baseline = { energy: 85, curiosity: 55, social: 50, sharing: 35, focus: 65, satisfaction: 50, fatigue: 0 }
type Axis = keyof typeof baseline
export type Affect = Record<Axis | 'at', number>
type Event = 'chat' | 'tool' | 'thought' | 'wake' | 'rest' | 'read'

const effects: Record<Event, Partial<Record<Axis, number>>> = {
  chat: { social: -1.5, sharing: -1 },
  tool: { focus: 3 },
  thought: { curiosity: 3, sharing: 4 },
  wake: { focus: 4 },
  rest: { energy: 8, fatigue: -12 },
  read: {}
}

export const affectPrompt = '可在 JSON 的 psyche.affect 中建议本轮短期变化，如 {"curiosity":4,"satisfaction":-2}。curiosity 好奇、social 社交需求、sharing 分享欲、focus 专注、satisfaction 满足。结合实际经历与人格倾向、置信度判断，只写有依据的增减量（-10 到 10）。精力与疲劳由系统按实际时长计算。可按本轮信息量、推理难度、兴趣与情绪压力选填 psyche.load：闲聊、兴趣交流、普通工作、深入思考、复杂工作、情绪冲突。仅持续对抗或强烈心理压力选情绪冲突。'

export type Resting = typeof baseline
export const expressionPrompt = '结合人格、关系和当前心理变化，在方案的 expression 字段写一句具体表达指令，体现语气、篇幅、主动追问或留白的变化。只写本次表达方式，省略心理读数、分析过程和其他聊天内容；疲劳时仍完整回答。'

// The model interprets the poles; only demonstrated, stable traits carry weight.
export function resting(character: Pick<import('./personality').Feature, 'value' | 'confidence' | 'stability'>[], links: unknown) {
  if (!Array.isArray(links)) return
  const target = { ...baseline }
  for (const axis of Object.keys(target) as Axis[]) {
    let sum = 0
    const used = new Set<number>()
    for (const link of links) {
      if (link?.axis !== axis || !Number.isInteger(link.index) || used.has(link.index)) continue
      const trait = character[link.index - 1]
      if (!trait || ![1, -1].includes(link.direction)) continue
      used.add(link.index)
      sum += link.direction * trait.value * trait.confidence * trait.stability
    }
    target[axis] += (axis === 'fatigue' ? 8 : 15) * Math.tanh(axis === 'fatigue' ? Math.max(0, sum) : sum)
  }
  return target
}

// Relationship descriptions stay in the people store. Only a signed impression
// from a confirmed, first-person relationship influences the resting state.
export function connection(links: import('../thinking/people').Link[] = [], observations: unknown) {
  if (!Array.isArray(observations)) return
  const seen = new Set<string>()
  let total = 0
  for (const item of observations) {
    const link = links[item?.index - 1]
    if (!link || link.from !== 'self' || link.status !== 'confirmed' || seen.has(link.to) ||
        ![1, 0, -1].includes(item.direction)) continue
    seen.add(link.to)
    total += item.direction
  }
  if (seen.size) return total / (seen.size + 1)
}

export function levels(personality = baseline, interest: number, feedback: number, rapport: number, practice: number): Resting {
  return { ...personality,
    curiosity: personality.curiosity + interest * 9,
    focus: personality.focus + interest * 3 + practice * 5,
    social: personality.social + rapport * 7 + feedback * 3,
    sharing: personality.sharing + interest * 4 + feedback * 8,
    satisfaction: personality.satisfaction + feedback * 5 + rapport * 4 }
}

// Half-lives in hours. Personality controls sensitivity independently from
// the current recovery target (which also includes practice and feedback).
const halfLife: Resting = { energy: 4, curiosity: 8, social: 9, sharing: 1.5, focus: 1, satisfaction: 6, fatigue: 2.5 }
const axes = Object.keys(baseline) as Axis[]

export function disposition(key: Axis, traits = baseline) {
  return Math.max(-1, Math.min(1, (traits[key] - baseline[key]) / (key === 'fatigue' ? 8 : 15)))
}

export function recoveryHours(key: Axis, traits = baseline) {
  const bias = disposition(key, traits)
  return halfLife[key] * (1 + (key === 'energy' || key === 'social' ? -bias : bias) / 3)
}

function daylight(at: number) {
  const date = new Date(at)
  const hour = date.getHours() + date.getMinutes() / 60 + date.getSeconds() / 3600
  return 4 * Math.cos((hour - 15) * Math.PI / 12)
}

// A verified milestone has diminishing returns as satisfaction approaches 100.
export function rewardProgress(mind: Affect) {
  mind.satisfaction += (100 - mind.satisfaction) * 0.15
  mind.energy += (100 - mind.energy) * 0.08
}

export function fatiguePressure(value: number) {
  return Math.max(0, value - 40) / 60
}

export function affect(previous: Affect | undefined, event: Event, change?: unknown, now = Date.now(),
  target = baseline, traits = baseline): Affect {
  const at = Math.max(now, previous?.at ?? now)
  const hours = (at - (previous?.at ?? at)) / 3_600_000
  const next: Affect = { ...(previous ?? target), at }
  if (previous && hours) for (const key of axes) {
    // Reserves rebuild faster with stamina and sociability. Stronger interests,
    // sustained focus and satisfaction linger for longer.
    const fraction = retention(hours, recoveryHours(key, traits))
    next[key] = target[key] + (previous[key] - target[key]) * fraction
    // Evolve the residual around a moving baseline, preserving phase across reads.
    if (key === 'energy') next.energy += daylight(at) - daylight(previous.at) * fraction
  }

  const effort = event !== 'rest' && event !== 'read'
  const strain = effort ? fatiguePressure(next.fatigue) : 0
  const interest = (next.curiosity - baseline.curiosity) / 45
  const coupled: Partial<Resting> = effort ? {
    focus: interest - 3 * strain, sharing: interest + (next.social - baseline.social) / 50 - strain
  } : {}
  const delta: Partial<Record<Axis, unknown>> = event !== 'read' && change && typeof change === 'object' ? change : {}
  for (const key of axes) {
    const suggestion = delta[key]
    const adjustment = typeof suggestion === 'number' && Number.isFinite(suggestion) ? Math.max(-10, Math.min(10, suggestion)) : 0
    const bias = disposition(key, traits)
    const extra = key === 'energy' || key === 'fatigue' ? 0 : adjustment + Math.abs(adjustment) * bias * 0.2
    let impact = effects[event][key] ?? 0
    if (key === 'social' && event === 'chat') impact *= 1 - bias / 3
    if (key === 'focus' && impact > 0) impact *= Math.max(0, Math.min(1, (100 - next.focus) / 35))
    next[key] = Math.max(0, Math.min(100, next[key] + impact + (coupled[key] ?? 0) + extra))
  }
  return next
}
