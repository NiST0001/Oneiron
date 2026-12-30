import { contentText, type AssistantMessage } from '@earendil-works/pi-ai'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import type { BotTurn } from '../runtime/turn'

export const missingReply = '行动没有返回回复正文'

export function toolReceipts(entries: readonly SessionEntry[]) {
  const names = new Set<string>()
  let used = false, succeeded = false, afterInput = false, groupImage = false
  for (const entry of entries) {
    if (entry.type !== 'message') continue
    const message = entry.message
    if (message.role === 'user') {
      afterInput = false
      names.clear()
    }
    if (message.role !== 'toolResult') continue
    used = true
    if (message.isError) continue
    succeeded = afterInput = true
    names.add(message.toolName)
    if (message.toolName === ONEIRON_TOOLS.group) groupImage = true
  }
  return { used, succeeded, afterInput, groupImage, names: [...names] }
}

export function replyError(text: string | undefined, required: boolean, toolCompleted: boolean) {
  return required && !text?.trim() && !toolCompleted ? missingReply : undefined
}

// Only the original message owns the SDK finish reason. Split bubbles contribute visible text.
export function privateOutcome(entries: SessionEntry[], split: WeakSet<AssistantMessage>, round: BotTurn,
  cognitive: boolean, aborted: boolean) {
  const replies = entries.flatMap(e => e.type === 'message' && e.message.role === 'assistant' ? [e.message] : [])
  const answer = replies.findLast(m => !split.has(m))
  const output = answer && replies.slice(replies.lastIndexOf(answer)).map(m => contentText(m.content, '')).join('\n')
  const stopped = aborted || answer?.stopReason === 'aborted'
  const tools = toolReceipts(entries)
  const error = answer?.errorMessage || (answer?.stopReason === 'length' ? '达到输出长度上限'
    : replyError(output, cognitive && !round.endTurn && !stopped && answer?.stopReason === 'stop', round.toolsOnly && tools.afterInput))
  const status = stopped ? 'aborted' : answer?.stopReason === 'stop' && !error ? 'completed' : 'failed'
  return { status, error, output, tools, usage: replies.map(m => m.usage) } as const
}
