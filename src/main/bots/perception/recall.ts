import type { Fact } from '../../../shared/bots'

const day = 86_400_000

export const recallGuide = '记忆清晰度只表示回想的完整程度。片段取自记录开头，可能省略条件或更正。熟悉仅表示检索命中。需要精确细节时先选中记忆，再由思考通过 perceptionRequest 回查完整记录，或由感知检索。'

function impression(fact: Fact, now: number) {
  if (fact.evidenceAt == null) return fact
  const age = (now - fact.evidenceAt) / day
  if (age < 30) return { ...fact, clarity: '清晰' }
  if (age >= 730) return { ...fact, clarity: '熟悉', content: '', excerpt: true }
  const [clarity, limit] = age >= 365 ? ['印象', 12] as const
    : age >= 180 ? ['模糊', 24] as const : ['大致记得', 96] as const
  const chars = Array.from(fact.content)
  return { ...fact, clarity,
    ...(chars.length > limit && { content: chars.slice(0, limit).join('') + '…', excerpt: true }) }
}

// Only automatic hits fade. Keep the source facts for evidence, status and explicit searches.
export function recallView(automatic: Fact[], now = Date.now()) {
  const views = new Map(automatic.map(fact => [fact.id, impression(fact, now)] as const))
  return (facts: Fact[], reviewIds: string[] = []) => {
    for (const id of reviewIds) views.delete(id)
    return facts.map(fact => views.get(fact.id) ?? fact)
  }
}
