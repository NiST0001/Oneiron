const openness = { 拒绝: -1, 暂缓: -0.5, 欢迎: 0.5, 主动延续: 1 }
export type Expectation = keyof typeof openness
export interface Forecast { expected?: Expectation }

export function forecast(value: unknown): Forecast {
  return typeof value === 'string' && Object.hasOwn(openness, value) ? { expected: value as Expectation } : {}
}

export function assessResponse(expected: Expectation | undefined, actual: Expectation | '恢复') {
  if (!expected || actual === '恢复') return
  return { expected, actual, gap: (openness[actual] - openness[expected]) / 2 }
}

// Only the abstract trade-off travels between conversations, never an example or a quote.
const tradeoffs = [
  ['先核实', '先行动'], ['主动靠近', '留出空间'], ['直说', '顾及感受'], ['坚持原则', '灵活变通'],
  ['兑现承诺', '调整优先级'], ['自己决定', '顺应他人'], ['探索新路', '沿用经验'], ['承认局限', '表现自信']
]

export const dissonancePrompt = `对照已有自我认识或价值取向与自己已经做过的事。仅当真实经历、已发言或执行回执体现新的落差时填 psyche.dissonance:{expected:原先自认的倾向,actual:实际选择}，两值取同一对的相反两端：${tradeoffs.map(pair => pair.join('/')).join('、')}。计划、猜想、他人的做法和已有疑问本身均跳过。dissonance 中待自省或存疑的取舍可留意新证据，试改时在相似情境尝试 expected，结合实际结果再判断。只作内部参考。`

export function assessDissonance(proposal: unknown) {
  const { expected, actual } = (proposal ?? {}) as { expected?: string; actual?: string }
  if (!expected || !actual || expected === actual) return
  if (tradeoffs.some(pair => pair.includes(expected) && pair.includes(actual))) return { expected, actual }
}

export const assessmentPrompt = '有完成条件时，在同一 JSON 中附加 "assessment":{"met":false,"evidence":"从 summary 原样摘录的实际结果","gap":"剩余差距或待核实项","adjustment":"下一步建议","effective":true}。summary 写明实际观察、工具结果或回执。逐项核对完成条件，证据全部满足时才填 met:true 并留空 gap。计划、已排期或待发送的 message 均属意图。仅在实际采用指定策略且有证据时评估 effective，部分有效可与目标尚未达成并存；其余省略 effective。'

export interface ExecutionAssessment {
  expected: string; actual: string; met: boolean; gap: string; adjustment: string
  strategy?: string; effective?: boolean
}

function text(value: unknown) {
  return typeof value === 'string' ? value.trim() : ''
}

export function assessExecution(criterion: string, summary: string, assessment: unknown, strategy?: string): ExecutionAssessment | undefined {
  const expected = criterion.trim(), actual = summary.trim()
  if (!expected || !actual) return
  const report = (assessment ?? {}) as Record<string, unknown>
  const evidence = text(report.evidence), gap = text(report.gap)
  const supported = !!evidence && actual.includes(evidence)
  const met = supported && report.met === true && !gap
  const result: ExecutionAssessment = {
    expected, actual, met,
    gap: gap || (met ? '' : '完成条件待核实'),
    adjustment: text(report.adjustment) || (met ? '' : '对照完成条件补查结果')
  }
  if (strategy?.trim()) {
    result.strategy = strategy.trim()
    if (supported && typeof report.effective === 'boolean') result.effective = report.effective
  }
  return result
}
