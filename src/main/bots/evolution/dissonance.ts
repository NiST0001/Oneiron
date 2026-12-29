import { assessDissonance } from '../feedback/deviation'
import type { Rhythm } from './rhythm'

export { dissonancePrompt } from '../feedback/deviation'

type Tension = { expected: string; actual: string; status: '待自省' | '存疑' | '试改'; at: number }
export interface DissonanceState { dissonance?: Tension[] }

export function recordDissonance(rhythm: Rhythm, proposal: unknown, at: number) {
  const tension = assessDissonance(proposal)
  if (!tension) return
  const prior = rhythm.dissonance ?? []
  rhythm.dissonance = [{ ...tension, status: '待自省', at },
    ...prior.filter(row => row.expected !== tension.expected && row.expected !== tension.actual)]
}

export function dissonanceContext(rhythm: Rhythm) {
  return rhythm.dissonance?.map(({ expected, actual, status }) => ({ expected, actual, status }))
}

export const introspectionPrompt = '对照 dissonance 与本组真实经历，先处理待自省项，可填 introspection:{expected:该项原值,result:存疑/试改/释怀,memoryId:本轮对应记忆编号}。证据不足保留疑问；愿调整做法选试改；新证据支持情境差异、修正自我认识或已改进时可释怀。试改和释怀须有对应记忆。修正认识需在行动方案中指出相应证据，交给 insights 逐步学习，疑问本身只作线索。'

export function introspect(rhythm: Rhythm, previous: Rhythm, proposal: unknown, memoryIds: string[]) {
  const { expected, result, memoryId } = (proposal ?? {}) as { expected?: string; result?: string; memoryId?: string }
  rhythm.dissonance = rhythm.dissonance?.flatMap<Tension>(row => {
    const prior = previous.dissonance?.find(item => item.expected === row.expected)
    if (!prior || prior.at !== row.at || prior.status !== row.status) return [row]
    if (row.expected === expected && memoryId && memoryIds.includes(memoryId)) {
      if (result === '释怀') return []
      if (result === '试改') return [{ ...row, status: '试改' }]
    }
    return row.status === '待自省' || (row.expected === expected && result === '存疑')
      ? [{ ...row, status: '存疑' }] : [row]
  })
  if (!rhythm.dissonance?.length) delete rhythm.dissonance
}
