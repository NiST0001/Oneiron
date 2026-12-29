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

export function affect(previous: Affect | undefined, event: Event, change?: unknown, now = Date.now()): Affect {
  const at = Math.max(now, previous?.at ?? now)
  const hours = (at - (previous?.at ?? at)) / 3_600_000
  const retention = 0.5 ** (hours / 2)
  const delta: Partial<Record<Axis, unknown>> = event !== 'read' && change && typeof change === 'object' ? change : {}
  const next = { ...baseline, at }
  for (const key of Object.keys(baseline) as Axis[]) {
    const value = previous?.[key] ?? baseline[key]
    const recovered = key === 'fatigue' ? Math.max(0, value - hours * 20)
      : baseline[key] + (value - baseline[key]) * retention
    const suggestion = delta[key]
    const adjustment = typeof suggestion === 'number' && Number.isFinite(suggestion) ? Math.max(-10, Math.min(10, suggestion)) : 0
    next[key] = Math.max(0, Math.min(100, recovered + (effects[event][key] ?? 0) + adjustment))
  }
  return next
}
