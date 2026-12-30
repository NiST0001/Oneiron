import { contentText, type AssistantMessage } from '@earendil-works/pi-ai'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { replyLines } from '../channels/replies'
import type { BotTurn } from '../runtime/turn'

export const missingReply = '行动没有返回回复正文'

// Only confirmed actions can stand in for a missing toolsOnly flag. A lookup is not delivery.
function actionReceipt(name: string, operation: unknown) {
  switch (name) {
    case ONEIRON_TOOLS.wakeup: return operation === 'schedule' || operation === 'update' || operation === 'cancel' || operation === 'complete'
    case ONEIRON_TOOLS.group:
    case ONEIRON_TOOLS.outreach: return operation === 'send'
    case 'write':
    case 'edit': return true
    case ONEIRON_TOOLS.relationship: return operation === 'update'
    case ONEIRON_TOOLS.avatar: return operation === 'set' || operation === 'remove'
    default: return false
  }
}

export function toolReceipts(entries: readonly SessionEntry[]) {
  const names = new Set<string>(), failed = new Set<string>(), actions = new Set<string>()
  const pending = new Map<string, { name: string; operation: unknown }>()
  let used = false, succeeded = false
  for (const entry of entries) {
    if (entry.type !== 'message') continue
    const message = entry.message
    if (message.role === 'user') {
      names.clear(); failed.clear(); actions.clear(); pending.clear()
    }
    if (message.role === 'assistant') {
      for (const part of message.content) if (part.type === 'toolCall') {
        pending.set(part.id, { name: part.name, operation: part.arguments.operation })
      }
    }
    if (message.role !== 'toolResult') continue
    used = true
    const call = pending.get(message.toolCallId)
    if (call?.name === message.toolName) pending.delete(message.toolCallId)
    if (message.isError) { failed.add(message.toolName); continue }
    if (message.toolName === ONEIRON_TOOLS.relationship && (message.details as { partial?: boolean } | undefined)?.partial) {
      failed.add(message.toolName)
    }
    succeeded = true
    names.add(message.toolName)
    if (call?.name === message.toolName && actionReceipt(call.name, call.operation)) actions.add(call.name)
  }
  const incomplete = [...new Set([...failed, ...Array.from(pending.values(), call => call.name)])]
  const complete = names.size > 0 && !incomplete.length
  return { used, succeeded, complete, names: [...names], actions: [...actions], incomplete }
}

type Receipts = ReturnType<typeof toolReceipts>

export function toolOnlyComplete(tools: Receipts, planned: boolean) {
  return tools.complete && (planned || tools.actions.length > 0)
}

export function toolIssue(tools: Receipts) {
  if (!tools.incomplete.length) return
  const done = tools.names.length ? `工具部分完成，成功：${tools.names.join('、')}` : '工具未完成'
  return `${done}；失败或缺少回执：${tools.incomplete.join('、')}`
}

export function replyError(text: string | undefined, required: boolean, toolCompleted: boolean) {
  return required && !text?.trim() && !toolCompleted ? missingReply : undefined
}

export function beforeTools(entries: readonly SessionEntry[]) {
  const start = entries.findLastIndex(e => e.type === 'message' && e.message.role === 'user') + 1
  return entries.slice(start).flatMap(e => {
    if (e.type !== 'message' || e.message.role !== 'assistant' || e.message.stopReason !== 'toolUse') return []
    return replyLines(contentText(e.message.content, ''))
  }).map(line => line.text).join('\n')
}

// Only the original message owns the SDK finish reason. Split bubbles contribute visible text.
export function privateOutcome(entries: SessionEntry[], split: WeakSet<AssistantMessage>, round: BotTurn,
  cognitive: boolean, aborted: boolean) {
  const replies = entries.flatMap(e => e.type === 'message' && e.message.role === 'assistant' ? [e.message] : [])
  const answer = replies.findLast(m => !split.has(m))
  let output = answer && replies.slice(replies.lastIndexOf(answer)).map(m => contentText(m.content, '')).join('\n')
  const stopped = aborted || answer?.stopReason === 'aborted'
  const tools = toolReceipts(entries)
  const required = cognitive && !round.endTurn && !stopped && answer?.stopReason === 'stop'
  let error = answer?.errorMessage || (answer?.stopReason === 'length' ? '达到输出长度上限' : undefined)
  if (required && !error && !replyLines(output ?? '').length) {
    output = beforeTools(entries)
    error = toolIssue(tools) ?? replyError(output, true, toolOnlyComplete(tools, round.toolsOnly))
  }
  const status = stopped ? 'aborted' : answer?.stopReason === 'stop' && !error ? 'completed' : 'failed'
  return { status, error, output, tools, usage: replies.map(m => m.usage) } as const
}
