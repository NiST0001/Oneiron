import { expect, it } from 'vitest'
import { thinkingNotes } from '../../../../src/main/bots/thinking/deliberation'
import { windowPlans } from '../../../../src/main/bots/perception/windows'

it('keeps psyche separate from action text and ignores intermediate observations', () => {
  expect(thinkingNotes('{"goal":"回答","expression":"简短温和，留点余地","psyche":{"affect":{"social":-4}}}', false).output)
    .toBe('目标：回答\n表达方式：简短温和，留点余地')
  const psyche = { note: '个人感受' }
  expect(thinkingNotes(JSON.stringify({ goal: '回答', psyche }), false)).toMatchObject({ output: '目标：回答', psyche })
  expect(thinkingNotes(JSON.stringify({ perceptionRequest: '核实', psyche }), false).psyche).toBeUndefined()
})

it('keeps each final observation with its own window, including silent decisions and custom formats', () => {
  const plans = windowPlans(JSON.stringify({ windows: [
    { window: 2, endTurn: true, psyche: { note: '乙' } },
    { window: 1, task: '回答', psyche: { note: '甲' } }
  ] }), 2, true, new Map())
  expect(plans).toMatchObject([
    { output: '{"task":"回答"}', psyche: { note: '甲' } },
    { output: '主动结束本轮', endTurn: true, psyche: { note: '乙' } }
  ])
})
