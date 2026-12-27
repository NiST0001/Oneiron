import type { Usage } from '@earendil-works/pi-ai'
import type { AgentSessionEvent } from '@earendil-works/pi-coding-agent'
import type { Stage } from '../../../shared/bots'
import { responsesDisplaySummary } from '../../../shared/responses-display-summary'
import type { SubagentSessionObserver } from '../../agent/subagent-session-observer'
import type { SubagentResult } from '../../agent/subagents'
import type { GroupProgress, GroupTurn } from '../groups'

import { replyPreview } from '../channels/replies'
import { afterContinue, CONTINUE } from './context'

export type GroupReporter = (event: GroupProgress) => void
export type GroupCommand = (argument: string, stop: boolean, progress?: GroupReporter) => Promise<string>

/** One member invocation. Count only settled SDK receipts, including failed stages. */
export function groupActivity(turn: GroupTurn, signal: AbortSignal, report?: GroupReporter) {
  let usage: { tokens: number; cost?: number; partial?: boolean } | undefined
  let unpriced = false
  const emit = (event: GroupProgress) => { if (!signal.aborted) report?.(event) }
  return {
    id: turn.id,
    get usage() { return usage },
    record(sample: Usage, coverage?: SubagentResult['costCoverage']) {
      usage ??= { tokens: 0 }
      usage.tokens += sample.totalTokens
      const priced = coverage !== 'unknown' && Number.isFinite(sample.cost?.total)
      if (priced) usage.cost = (usage.cost ?? 0) + sample.cost.total
      unpriced ||= !priced || coverage === 'partial'
      if (unpriced && usage.cost !== undefined) usage.partial = true
    },
    observer(role: Stage | 'memory'): SubagentSessionObserver | undefined {
      if (!report) return
      let preview = replyPreview()
      const tools = new Map<string, string>()
      let stage: string = role, closed = false, prefix = '', start = true, hasText = false, hasSummary = false
      const finish = () => {
        if (!closed && tools.size) emit({ tool: '' })
        closed = true
      }
      const change = (next: string) => {
        if (stage === next) return
        stage = next
        emit({ stage })
      }
      return {
        running() { emit({ stage }) },
        cancelling: finish,
        finish,
        event(event: AgentSessionEvent) {
          if (closed || signal.aborted) return
          if (event.type === 'tool_execution_start' || event.type === 'tool_execution_end') {
            if (event.type === 'tool_execution_start') tools.set(event.toolCallId, event.toolName)
            else tools.delete(event.toolCallId)
            change(role)
            emit({ tool: [...tools.values()].join('、') })
            return
          }
          // Stage output contains private prompts, memory and plans. Only the
          // action session produces public dialogue and verified summaries.
          if (role !== 'action') return
          if (event.type === 'message_end' && event.message.role === 'assistant') {
            const summary = responsesDisplaySummary(event.message)?.text
            if (summary) {
              emit({ thinking: (hasSummary ? '\n\n' : '') + summary })
              hasSummary = true
            }
            prefix = ''; start = true; preview = replyPreview()
          }
          if (event.type !== 'message_update' || event.message.role !== 'assistant') return
          const part = event.assistantMessageEvent
          if (part.type === 'thinking_start' || part.type === 'thinking_delta') change('thinking')
          if (part.type !== 'text_delta' || !part.delta) return
          change('replying')
          // A pass can arrive split over several SDK deltas.
          prefix += part.delta
          if (start && turn.phase === 'discuss') {
            const head = prefix.trimStart()
            if ('[[PASS]]'.startsWith(prefix.trim()) || CONTINUE.startsWith(head)) return
            if (head.startsWith(CONTINUE)) {
              const text = afterContinue(head)
              if (!text) return
              prefix = text
            }
          }
          const visible = preview(prefix)
          prefix = ''
          if (!visible) return
          emit({ text: (start && hasText ? '\n\n' : '') + visible })
          start = false; hasText = true
        }
      }
    },
    retaining() { emit({ stage: 'memory' }) }
  }
}
