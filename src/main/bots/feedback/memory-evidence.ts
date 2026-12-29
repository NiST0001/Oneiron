import type { ImageContent } from '@earendil-works/pi-ai'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotChannel } from '../../../shared/bots'

export interface WorkerAnswer { session: string; status: string; text: string }
export interface Evidence {
  turn: string
  entry: string
  kind: 'call' | 'result' | 'worker' | 'image'
  name?: string
  callId?: string
  status?: string
  text?: string
  args?: unknown
  image?: ImageContent
}

// Only material visible to the action model. Tool details, reasoning and SDK
// metadata stay in their original session. Private media stays in SDK storage.
export function actionEvidence(turn: string, branch: SessionEntry[], workers: WorkerAnswer[] = []) {
  const items: Evidence[] = []
  for (const entry of branch) {
    if (entry.type !== 'message') continue
    const m = entry.message, base = { turn, entry: entry.id }
    if (m.role === 'assistant') {
      for (const part of m.content) if (part.type === 'toolCall') {
        items.push({ ...base, kind: 'call', name: part.name, callId: part.id, args: part.arguments })
      }
    } else if (m.role === 'toolResult' || m.role === 'user') {
      if (typeof m.content === 'string') continue
      const tool = m.role === 'toolResult' ? { name: m.toolName, callId: m.toolCallId } : undefined
      if (tool) items.push({ ...base, ...tool, kind: 'result', status: m.role === 'toolResult' && m.isError ? 'error' : 'ok',
        text: m.content.flatMap(part => part.type === 'text' ? [part.text] : []).join('\n') })
      for (const part of m.content) if (part.type === 'image') items.push({ ...base, ...tool, kind: 'image', image: part })
    }
  }
  for (const { session, status, text } of workers) items.push({ turn, entry: turn, kind: 'worker', name: session, status, text })
  return items
}

// Reuse the permitted memory search tool, with a reader scoped to one child.
export function evidenceReader(items: Evidence[], call: BotChannel) {
  const index = items.map(({ turn, entry, kind, name, callId, status, text, image }, i) => ({
    turn, entry, kind, name, callId, status, query: `evidence:${i + 1}`, chars: text?.length, mimeType: image?.mimeType
  }))
  async function read(query: string) {
    const match = /^evidence:(\d+)$/.exec(query)
    const item = match ? items[Number(match[1]) - 1] : undefined
    if (item?.image) return { content: [item.image], details: {} }
    const text = !match ? JSON.stringify(await call({ action: 'recall', query }))
      : item ? item.text ?? JSON.stringify(item.args) : '本批无此记录'
    return { content: [{ type: 'text' as const, text }], details: {} }
  }
  return { index, read }
}
