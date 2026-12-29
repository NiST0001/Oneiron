import { expect, it } from 'vitest'
import { assessDissonance, assessExecution, assessResponse } from '../../../../src/main/bots/feedback/deviation'

it('compares attributed reactions and recognizes only opposite choices on the same axis', () => {
  expect(assessResponse('主动延续', '拒绝')).toEqual({ expected: '主动延续', actual: '拒绝', gap: -1 })
  expect(assessResponse('欢迎', '恢复')).toBeUndefined()
  expect(assessDissonance({ expected: '先核实', actual: '直说' })).toBeUndefined()
  expect(assessDissonance({ expected: '先核实', actual: '先行动', quote: '原文' }))
    .toEqual({ expected: '先核实', actual: '先行动' })
})

it('requires a criterion and evidence from the execution summary before closing a goal', () => {
  const report = { met: true, evidence: '收到两份回执', effective: true }
  expect(assessExecution('', report.evidence, report)).toBeUndefined()
  expect(assessExecution('交付两份', ' ', report)).toBeUndefined()
  for (const assessment of [undefined, { met: true }, report]) {
    const result = assessExecution('交付两份', '正在发送', assessment, '分开发送')
    expect(result?.met).toBe(false)
    expect(result?.gap).toBeTruthy()
    expect(result?.effective).toBeUndefined()
  }
  expect(assessExecution('交付两份', '分开发送，收到两份回执', report)).toEqual({
    expected: '交付两份', actual: '分开发送，收到两份回执', met: true, gap: '', adjustment: ''
  })
})

it('keeps strategy feedback and unresolved gaps separate from goal completion', () => {
  const assessment = { met: true, evidence: '第一份已送达', gap: '第二份待确认', adjustment: '补查回执', effective: true }
  expect(assessExecution('交付两份', '第一份已送达', assessment, '分开发送')).toEqual({
    expected: '交付两份', actual: '第一份已送达', met: false, gap: assessment.gap,
    adjustment: assessment.adjustment, strategy: '分开发送', effective: true
  })
})
