import { expect, it } from 'vitest'
import { feelingView } from '../../../../src/main/bots/evolution/feelings'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { innerView } from '../../../../src/main/bots/evolution/state'
import { thinkingNotes } from '../../../../src/main/bots/thinking/deliberation'
import { absorb, type Psyche } from '../../../../src/main/bots/thinking/psyche'
import { toolMind } from '../../../../src/shared/bots'

it('accumulates small stimuli and lets concurrent feelings settle at different rates', () => {
  const input: Psyche = { feelings: [
    { emotion: '期待', cause: '约定', intensity: 20 }, { emotion: '失落', cause: '挫折', intensity: 40 }
  ] }
  const first = absorb(undefined, 'chat', input)
  const next = absorb(first, 'chat', { feelings: input.feelings!.slice(0, 1) })
  expect(feelingView(next, next.at).map(f => f.intensity)).toEqual([40, 36])
  const later = recover(next, next.at + 12 * 3600_000)
  expect(feelingView(later, later.at).map(f => f.intensity)).toEqual([18, 10])
  expect(innerView(next, toolMind).feelings).toBeUndefined()
  expect(absorb(undefined, 'chat', input, [], undefined, undefined, { mood: false }).feelings).toBeUndefined()
})

it('passes expression guidance without sending the private observation to action', () => {
  const psyche = { disclosure: '含蓄', feelings: [{ emotion: '期待', cause: '约定', intensity: 50 }] }
  const plan = thinkingNotes(JSON.stringify({ goal: '回复', psyche, expression: '轻声道谢' }), false)
  expect(plan.output).toContain('自然流露')
  expect(plan.output).toContain('轻声道谢')
  expect(plan.output).not.toMatch(/期待|约定|50/)
})
