import { objectRecord as record } from './object-record'
import type { ImageContent } from '../../../shared/types'
import type { NativeToolImages } from '../../../shared/desktop-protocol/native-tool-images'
import { isNativeAttachmentMimeType } from '../../../shared/desktop-protocol/native-attachments'
import type { HistoryToolLink } from './history-file-changes'

const privateKey = /^(?:_?oneiron.*(?:source|receipt|private)|source|private|parentToolCallId|widgetKey|widgetLines)$/i
const privateRecord = (value: Record<string, unknown>) => Object.keys(value).some(key => privateKey.test(key))

/** Only the frozen transfer may share this assistant-wide veto across results/pages. */
export type HistoryAssistantImagePrivacy = WeakMap<HistoryToolLink['assistant'], boolean>

function assistantIsPrivate(assistant: HistoryToolLink['assistant'], cache?: HistoryAssistantImagePrivacy): boolean {
  const cached = cache?.get(assistant)
  if (cached !== undefined) return cached
  const blocked = privateRecord(assistant) || !Array.isArray(assistant.content)
    || assistant.content.some(part => !record(part) || privateRecord(part))
  cache?.set(assistant, blocked)
  return blocked
}

/** The link is resolved from the original SDK branch, never a peer-supplied
 * display receipt. Ordinary result images carry no privileged source authority. */
export function historyToolImageCandidates(link: HistoryToolLink, assistantPrivacy?: HistoryAssistantImagePrivacy): {
  receipt: NativeToolImages; candidates: Array<{ item: NativeToolImages['items'][number]; image: ImageContent }>
} | undefined {
  const { assistantEntryId, assistant, call, result } = link
  if (result.isError !== false || !Array.isArray(result.content)
    || !result.content.some(part => record(part) && part.type === 'image')
    || privateRecord(call) || privateRecord(result) || (record(result.details) && privateRecord(result.details))
    || result.content.some(part => !record(part) || privateRecord(part)) || assistantIsPrivate(assistant, assistantPrivacy)) return
  const candidates: Array<{ item: NativeToolImages['items'][number]; image: ImageContent }> = []
  if (record(result.details) && Object.hasOwn(result.details, 'imageGeneration')) return
  const receipt: NativeToolImages = { version: 1, kind: 'inline', assistantEntryId, items: [], omitted: 0 }
  for (const [partIndex, part] of result.content.entries()) {
    if (!record(part) || part.type !== 'image' || Object.keys(part).length !== 3 || !Object.hasOwn(part, 'data') || !Object.hasOwn(part, 'mimeType')
      || !isNativeAttachmentMimeType(part.mimeType) || typeof part.data !== 'string'
      || !part.data.length || part.data.length % 4 !== 0
      || /^(?:data:|https?:|file:)/i.test(part.data)) continue
    const item = { partIndex, thumbnail: null }
    receipt.items.push(item)
    candidates.push({ item, image: { type: 'image', mimeType: part.mimeType, data: part.data } })
  }
  return receipt.items.length ? { receipt, candidates } : undefined
}
