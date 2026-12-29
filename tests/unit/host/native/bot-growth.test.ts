import { expect, it } from 'vitest'
import { evolve, halfLife, visible, type Feature } from '../../../../src/main/bots/evolution/personality'
import { rateFact, visibleFact } from '../../../../src/main/memory/scores'
import type { Insight, MemoryChange } from '../../../../src/shared/bots'

const day = 86_400_000
const fact: MemoryChange = { operation: 'remember', content: '经历', weight: 100, confidence: 100 }
const trait: Insight = { kind: 'growth', name: '探索', summary: '主动尝试', target: 1, reason: '', sourceIds: [] }
const evidence = (evidenceAt: number) => ({ evidenceAt, confidence: 90 })

it('builds importance independently from reliability and discounts repeated ratings', () => {
  const first = rateFact(fact, undefined, 0)
  expect(first).toEqual({ weight: 82, confidence: 92, scoredAt: 0 })
  expect(rateFact({ ...fact, weight: 15 }, undefined, 0)).toMatchObject({ weight: 15, confidence: 92 })
  expect(rateFact(fact, first, 0)).toEqual(first)
  const later = rateFact(fact, first, 7 * day)
  expect(later.weight).toBeGreaterThan(first.weight)
  expect(later.confidence).toBeGreaterThan(first.confidence)
  expect(visibleFact(first, 365 * day)).toEqual({ weight: 82, confidence: 46 })
  expect(rateFact({ ...fact, confidence: 20 }, later, 7 * day).confidence).toBeLessThan(70)
  expect(visibleFact({ weight: 100, confidence: 100 }, 365 * day).confidence).toBe(100)
})

it('makes spaced experiences count more than a burst, even across separate reviews', () => {
  const burst = evolve(undefined, trait, Array.from({ length: 100 }, () => evidence(0)), 0)!
  expect(burst.confidence).toBeLessThan(0.4)
  let steady = evolve(undefined, trait, [evidence(0), evidence(day)], day)!
  expect(steady.confidence).toBeCloseTo(0.38, 2)
  let rapid = evolve(undefined, trait, [evidence(0), evidence(0)], 0)!
  for (let n = 2; n < 100; n++) {
    steady = evolve(steady, trait, [evidence(n * day)], n * day)!
    rapid = evolve(rapid, trait, [evidence(0)], 0)!
  }
  expect(rapid.confidence).toBeCloseTo(burst.confidence)
  expect(steady.confidence).toBeGreaterThan(0.88)
  expect(steady.confidence).toBeLessThan(0.97)
  expect(steady.stability).toBeLessThan(0.9)
  expect(steady.value).toBeGreaterThan(rapid.value)
  expect(steady.value).toBeLessThan(0.96)
})

it('weakens conviction before reversing an established trait and preserves locks', () => {
  const old: Feature = { ...evolve(undefined, trait, [evidence(0), evidence(0)], 0)!,
    value: 1, confidence: 1, stability: 0.95 }
  expect(visible(old, halfLife).confidence).toBe(0.5)
  const locked = { ...old, locked: true }
  expect(visible(locked, halfLife)).toEqual(locked)
  expect(evolve(locked, trait, [evidence(day)], day)).toBeUndefined()
  const reverse = { ...trait, target: -1 }
  let changed = evolve(old, reverse, [evidence(day)], day)!
  expect(changed.value).toBeGreaterThan(0.9)
  expect(changed.stability).toBeLessThan(0.85)
  expect(changed.confidence).toBeLessThan(0.9)
  for (let n = 2; n <= 30; n++) changed = evolve(changed, reverse, [evidence(n * day)], n * day)!
  expect(changed.value).toBeLessThan(0)
})
