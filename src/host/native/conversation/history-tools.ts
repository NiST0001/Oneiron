import { objectRecord as record } from './object-record'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import { historyRedacted } from './history-branch'
import { finishHistory } from './history-work'

export const sensitivePath = /(?:^|[\\/])(?:\.env(?:\.[^\\/]*)?|\.git|\.ssh|\.gnupg|\.aws|\.npmrc|\.netrc|\.pypirc|\.docker|\.config|auth\.json|id_(?:rsa|ed25519)|[^\\/]*(?:password|secret|credential|token)[^\\/]*)(?:[\\/]|$)|\.(?:pem|key|p12|pfx|jks|kdbx)$/i
// Conservative display exclusions for known credential and media forms. This
// is not a general-purpose secret detector. Never send a clipped unsafe prefix.
export const unsafeText = /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\uD800-\uDFFF\uFFFD\p{Bidi_Control}]|-----BEGIN[ -]|\b(?:sk[-_][\w-]{8,}|gh[pousr]_[\w-]{8,}|github_pat_[\w-]{8,}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[\w-]+|Bearer[\t ]+\S+)|(?:api[_ -]?key|access[_ -]?key|authorization|password|passwd|secret|(?:access|refresh|auth)[_ -]?token|client[_ -]?secret|private[_ -]?key|token)["']?\s*[:=]\s*\S|:\/\/[^\s/@]+:[^\s/@]+@|data:[^\s,]{0,128},|<svg\b|[A-Za-z0-9+/]{96,}={0,2}/iu
const id = (v: unknown): v is string => typeof v === 'string' && v.length > 0 && !v.includes('\0')
const nested = (r: Record<string, unknown>) => r.parentToolCallId != null || r.widgetKey !== undefined || r.widgetLines !== undefined
const verifiedPages = new WeakSet<object>()

export const isVerifiedHistoryPage = (value: object) => verifiedPages.has(value)

export function markVerifiedHistoryPage(page: object): void {
  verifiedPages.add(page)
}

export interface HistoryToolLink {
  assistantEntryId: string
  assistant: Record<string, unknown>
  name: string
  userEntryId: string
  call: Record<string, unknown>
  callPartIndex?: number
  result: Record<string, unknown>
}

/** Resolve original IDs before projecting any result text. Only page IDs are
 * indexed, but duplicates on the full selected ancestry invalidate the link.
 * Off-branch rows and custom replacements are not inputs. */
export function resolveHistoryTools(branch: readonly SessionEntry[], window: readonly SessionEntry[]): ReadonlyMap<string, HistoryToolLink> {
  const wanted = new Set<string>()
  for (const entry of window) {
    if (entry.type === 'message' && entry.message.role === 'toolResult' && id(entry.message.toolCallId)) {
      wanted.add(entry.message.toolCallId)
    }
  }
  return finishHistory(scanHistoryTools(branch, wanted))
}

export function* scanHistoryTools(branch: readonly SessionEntry[], wanted: ReadonlySet<string>): Generator<void, ReadonlyMap<string, HistoryToolLink>> {
  const links = new Map<string, HistoryToolLink>()
  if (!wanted.size) return links
  const calls = new Map<string, { assistantEntryId: string; assistant: Record<string, unknown>; userEntryId: string; group: number; call: Record<string, unknown>; callPartIndex: number } | null>()
  const results = new Map<string, { entryId: string; userEntryId: string; group: number; result: Record<string, unknown> } | null>()
  let userEntryId = '', group = 0
  for (const entry of branch) {
    yield
    if (entry.type === 'compaction' || entry.type === 'branch_summary') { group++; continue }
    if (entry.type !== 'message' || !record(entry.message)) continue
    const message: Record<string, unknown> = entry.message
    if (message.role === 'user') {
      userEntryId = !historyRedacted(message) && !nested(message) && (typeof message.content === 'string' || (Array.isArray(message.content)
        && !message.content.some(part => record(part) && nested(part))
        && (!message.content.length || message.content.some(part => record(part) && !historyRedacted(part)
          && part.type === 'text' && typeof part.text === 'string'))))
        ? entry.id : ''
      group++
    } else if (message.role === 'assistant') {
      group++
      if (!Array.isArray(message.content)) continue
      const opaque = historyRedacted(message) || nested(message) || message.content.some(p => !record(p) || !id(p.type) || nested(p)
        || (p.type === 'text' && typeof p.text !== 'string'))
      for (const [callPartIndex, part] of message.content.entries()) {
        yield
        if (!record(part) || part.type !== 'toolCall' || !id(part.id) || !wanted.has(part.id)) continue
        // A hidden ID still consumes its identity; a later duplicate stays ambiguous.
        calls.set(part.id, calls.has(part.id) || opaque || historyRedacted(part) || !id(part.name)
          ? null : { assistantEntryId: entry.id, assistant: message, userEntryId, group, call: part, callPartIndex })
      }
    } else if (message.role === 'toolResult' && id(message.toolCallId) && wanted.has(message.toolCallId)) {
      results.set(message.toolCallId, results.has(message.toolCallId) || historyRedacted(message)
        ? null : { entryId: entry.id, userEntryId, group, result: message })
    }
  }
  for (const [callId, result] of results) {
    yield
    const call = calls.get(callId)
    if (!call || !result || call.group !== result.group || call.userEntryId !== result.userEntryId) continue
    const name = call.call.name
    if (!id(name) || result.result.toolName !== name || nested(result.result)) continue
    // Context makes the whole tool-result row opaque on any redacted part.
    const { content } = result.result
    if (Array.isArray(content) && content.some(historyRedacted)) continue
    links.set(result.entryId, { assistantEntryId: call.assistantEntryId, assistant: call.assistant, name, userEntryId: call.userEntryId, call: call.call,
      callPartIndex: call.callPartIndex, result: result.result })
  }
  return links
}
