import { expect, it } from 'vitest'
import { recallView } from '../../../../src/main/bots/perception/recall'

const day = 86_400_000
const now = 365 * day
const fact = { id: 'a', content: '🌙'.repeat(100) + '原文结尾', weight: 90, confidence: 38, revision: 3 }

it('按原证据时间呈现心智记忆，只摘录原文，保留未知时间和评分', () => {
  const facts = [29, 30, 180, 365, 730].map(age => ({ ...fact, id: String(age), evidenceAt: now - age * day }))
  const view = recallView([...facts, fact], now)
  expect(view([...facts, fact])).toMatchObject([
    { clarity: '清晰', content: fact.content },
    { clarity: '大致记得', content: '🌙'.repeat(96) + '…', excerpt: true },
    { clarity: '模糊', content: '🌙'.repeat(24) + '…', excerpt: true, confidence: 38, weight: 90 },
    { clarity: '印象', content: '🌙'.repeat(12) + '…', excerpt: true },
    { clarity: '熟悉', content: '', excerpt: true },
    fact
  ])
  expect(facts.every(row => row.content === fact.content)).toBe(true)
})

it('本轮按编号回查后持续提供完整记忆，补查命中保持原文，其余自动召回仍分级', () => {
  const a = { ...fact, evidenceAt: 30 * day }, b = { ...a, id: 'b' }, extra = { ...a, id: 'extra' }
  const facts = [a, b]
  const view = recallView(facts, now)
  facts.push(extra)
  expect(view(facts, ['a'])).toEqual([a, expect.objectContaining({ clarity: '模糊' }), extra])
  expect(view([a])).toEqual([a])
  expect(recallView(facts, now)([a])[0]).toMatchObject({ clarity: '模糊' })
})
