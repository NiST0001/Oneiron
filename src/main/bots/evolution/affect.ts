const baseline = { energy: 85, curiosity: 55, social: 50, sharing: 35, focus: 65, satisfaction: 50, fatigue: 0 }
type Axis = keyof typeof baseline
export type Affect = Record<Axis | 'at', number>
type Event = 'chat' | 'tool' | 'thought' | 'wake' | 'rest' | 'read'

const effects: Record<Event, Partial<Record<Axis, number>>> = {
  chat: { energy: -2, social: -5, sharing: -2, fatigue: 2 },
  tool: { energy: -4, focus: 3, fatigue: 5 },
  thought: { energy: -8, curiosity: 3, sharing: 4, fatigue: 16 },
  wake: { energy: -12, focus: 4, fatigue: 24 },
  rest: { energy: -2, focus: -2, fatigue: 8 },
  read: {}
}

export const affectPrompt = '可在 JSON 的 psyche.affect 中建议本轮短期变化，如 {"curiosity":4,"satisfaction":-2}。energy 精力、curiosity 好奇、social 社交需求、sharing 分享欲、focus 专注、satisfaction 满足、fatigue 疲劳。结合实际经历与人格倾向、置信度判断，只写有依据的增减量（-10 到 10），日常消耗与时间恢复由系统另计。'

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

export function recoverFatigue(value: number, hours: number, floor = 0) {
  return Math.max(floor, value - hours * 20)
}

export function fatiguePressure(value: number) {
  return Math.max(0, value - 40) / 60
}

export function affect(previous: Affect | undefined, event: Event, change?: unknown, now = Date.now(), target = baseline): Affect {
  const at = Math.max(now, previous?.at ?? now)
  const hours = (at - (previous?.at ?? at)) / 3_600_000
  const retention = 0.5 ** (hours / 2)
  const delta: Partial<Record<Axis, unknown>> = event !== 'read' && change && typeof change === 'object' ? change : {}
  const next = { ...baseline, at }
  // Couple actual events once. Reading the panel never compounds an effect.
  const effort = event === 'chat' || event === 'thought' || event === 'wake' || event === 'tool'
  const strain = effort ? fatiguePressure(recoverFatigue(previous?.fatigue ?? 0, hours)) : 0
  const interest = effort ? ((previous?.curiosity ?? 55) - 55) * retention / 45 : 0
  const coupled: Partial<Resting> = {
    energy: -2 * strain, focus: interest - 3 * strain,
    sharing: interest + (effort ? ((previous?.social ?? 50) - 50) * retention / 50 : 0) - strain
  }
  for (const key of Object.keys(baseline) as Axis[]) {
    const value = previous?.[key] ?? target[key]
    const recovered = key === 'fatigue' && value >= target[key] ? recoverFatigue(value, hours, target[key])
      : target[key] + (value - target[key]) * retention
    const suggestion = delta[key]
    const adjustment = typeof suggestion === 'number' && Number.isFinite(suggestion) ? Math.max(-10, Math.min(10, suggestion)) : 0
    next[key] = Math.max(0, Math.min(100, recovered + (effects[event][key] ?? 0) + (coupled[key] ?? 0) + adjustment))
  }
  return next
}
