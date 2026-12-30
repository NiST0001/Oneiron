import { contentText } from '@earendil-works/pi-ai'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotChannel, PlanReview, WakePlan } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export const planPrompt = '逐项对照 pendingPlans，已兑现的事项避免重做。可填 psyche.planReviews:[{id,evidence:成功工具结果或已交付私聊正文的逐字摘录,tool:工具名,progress:仅部分完成时填写剩余步骤,stageMet:关联阶段全部条件也已达成才填true}]。本轮写入文件可填 tool:write或edit 和 target:完整文件路径，省略 evidence，执行成功后才记账。私聊文字交付可填预定原句并省略 tool，把这句写进行动指令。计划、承诺、尝试和查询状态均跳过；区分同名任务、对象与日期。'

export function pendingPlans(plans?: WakePlan[]) {
  return plans?.filter(p => !p.interrupted).map(({ id, intent, at, progress }) => ({ id, intent, at, progress }))
}

// A proposal selects a real result. Only the current turn can supply a prospective tool result.
export function planReceipt(plan: WakePlan, review: PlanReview, entries: readonly SessionEntry[], current = false) {
  const quote = typeof review.evidence === 'string' ? review.evidence.trim() : ''
  if (!quote && !(current && (review.tool === 'write' || review.tool === 'edit') && review.target)) return
  const calls = new Map<string, string>()
  for (const entry of entries) {
    if (entry.type !== 'message') continue
    const m = entry.message
    if (m.role === 'assistant' && m.stopReason === 'toolUse') {
      for (const part of m.content) {
        if (part.type === 'toolCall' && (quote || part.arguments.path === review.target)) calls.set(part.id, part.name)
      }
    }
    if (Date.parse(entry.timestamp) < (plan.updatedAt ?? 0)) continue
    let text: string
    if (review.tool) {
      if (m.role !== 'toolResult' || m.isError || m.toolName !== review.tool ||
        m.toolName === ONEIRON_TOOLS.wakeup || calls.get(m.toolCallId) !== m.toolName) continue
      text = contentText(m.content, '').trim()
    } else {
      if (m.role !== 'assistant' || m.stopReason !== 'stop' || m.errorMessage) continue
      text = contentText(m.content, '').trim()
      if (text === '[[PASS]]') continue
    }
    if (text && text.includes(quote)) return { ...review, evidence: quote || text }
  }
}

export async function reviewPlans(call: BotChannel, plans: WakePlan[] | undefined, proposals: PlanReview[] | undefined,
  entries: readonly SessionEntry[], current = false, delivered?: string) {
  if (!plans?.length || !Array.isArray(proposals)) return
  const pending = new Map(plans.filter(p => !p.interrupted).map(p => [p.id, p]))
  for (const proposal of proposals) {
    const expected = pending.get(proposal?.id)
    if (!expected) continue
    const text = typeof proposal.evidence === 'string' && proposal.evidence.trim()
    const review = !proposal.tool && text && delivered?.includes(text) ? proposal
      : planReceipt(expected, proposal, entries, current)
    if (!review) continue
    await call({ action: 'wakeup', edit: { operation: review.progress ? 'update' : 'complete',
      id: expected.id, expected, review } })
    pending.delete(expected.id)
  }
}
