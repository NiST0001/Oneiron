import { userDisplayParts } from '../../../shared/user-image-hints'
import { objectRecord as record } from './object-record'
import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import { NATIVE_ATTACHMENT_PREVIEW_LIMITS, NATIVE_ATTACHMENT_PREVIEW_MIME_TYPES } from '../../../shared/desktop-protocol/native-attachment-preview'
import { isNativeAttachmentMimeType, nativeAttachmentExtension } from '../../../shared/desktop-protocol/native-attachments'
import { NATIVE_USER_IMAGES, type NativeUserImages } from '../../../shared/desktop-protocol/native-user-images'
import { NATIVE_TOOL_IMAGES } from '../../../shared/desktop-protocol/native-tool-images'
import type { ImageContent, WireEntry } from '../../../shared/types'
import type { TurnTiming } from '../../../shared/conversation-timing'
import { deriveNativeAttachmentThumbnail } from '../media/attachment-preview'
import { decodeNativePreviewPng, encodeNativePreviewPng } from '../media/attachment-preview-codec'
import type { HistoryToolLink } from './history-tools'
import { historyToolImageCandidates, type HistoryAssistantImagePrivacy } from './history-tool-images'
import { historyRedacted } from './history-branch'
import type { HistoryCheckpoint } from './history-work'
import type { NativeDraftSnapshot } from './draft-store'
import { splitReferenceBlocks } from '../media/text-references'

export type HistoryJpegEncoder = Parameters<typeof deriveNativeAttachmentThumbnail>[3]
const privateSource = (v: Record<string, unknown>) => ['widgetKey', 'widgetLines', 'source', 'private',
  'parentToolCallId', 'toolCallId', 'toolName'].some(key => Object.hasOwn(v, key))
const inlineBytes = /^[A-Za-z0-9+/]+={0,2}$/

function userContent(original: unknown): string | unknown[] | undefined {
  if (!record(original) || original.role !== 'user' || historyRedacted(original) || privateSource(original)) return
  const { content } = original
  if (typeof content === 'string') return content
  if (Array.isArray(content) && !content.some(part => record(part) && privateSource(part))) return content
}

function userImage(part: unknown) {
  if (!record(part) || historyRedacted(part) || part.type !== 'image' || Object.keys(part).length !== 3
    || !isNativeAttachmentMimeType(part.mimeType) || typeof part.data !== 'string' || !part.data.length
    || part.data.length % 4 !== 0 || !inlineBytes.test(part.data)) return
  return { type: 'image' as const, data: part.data, mimeType: part.mimeType }
}

/** Host-only input. Use the same admitted parts and order as the image strip. */
export function historyUserDraft(entry: SessionEntry): NativeDraftSnapshot | undefined {
  if (entry.type !== 'message') return
  const content = userContent(entry.message)
  if (content === undefined) return
  const attachments: NativeDraftSnapshot['attachments'] = []
  let text = ''
  if (typeof content === 'string') text = content
  else for (const part of userDisplayParts(content)) {
    if (!record(part) || historyRedacted(part)) continue
    if (part.type === 'text' && typeof part.text === 'string') text += part.text
    const image = userImage(part)
    if (image) attachments.push({ name: `image-${attachments.length + 1}.${nativeAttachmentExtension(image.mimeType)}`,
      mimeType: image.mimeType, bytes: Buffer.from(image.data, 'base64') })
  }
  if (text || attachments.length) return { ...splitReferenceBlocks(text), attachments }
}

// Read only the header for the first paint. The helper's oriented raster wins on delivery.
function previewSize(image: ImageContent) {
  const b = Buffer.from(image.data.slice(0, 65536), 'base64')
  const scaled = (width: number, height: number) => {
    if (!width || !height) return
    const side = NATIVE_ATTACHMENT_PREVIEW_LIMITS.dimension
    const largest = Math.max(width, height, side)
    const scale = (value: number) => Math.max(1, Math.floor(value * side / largest))
    return { width: scale(width), height: scale(height) }
  }
  if (b.length >= 24 && b.toString('hex', 0, 8) === '89504e470d0a1a0a') return scaled(b.readUInt32BE(16), b.readUInt32BE(20))
  if (b.length >= 10 && b.toString('ascii', 0, 3) === 'GIF') return scaled(b.readUInt16LE(6), b.readUInt16LE(8))
  if (b.length >= 30 && b.toString('ascii', 8, 12) === 'WEBP') {
    switch (b.toString('ascii', 12, 16)) {
      case 'VP8X': return scaled(1 + b.readUIntLE(24, 3), 1 + b.readUIntLE(27, 3))
      case 'VP8 ': return scaled(b.readUInt16LE(26) & 16383, b.readUInt16LE(28) & 16383)
      case 'VP8L': return scaled(1 + (b.readUInt16LE(21) & 16383), 1 + ((b.readUIntLE(22, 3) >> 6) & 16383))
    }
  }
  if (b[0] === 255 && b[1] === 216) {
    for (let i = 2; i + 9 <= b.length && b[i] === 255;) {
      const marker = b[i + 1]!
      if (marker === 255) { i++; continue }
      if (marker >= 192 && marker <= 195) return scaled(b.readUInt16BE(i + 7), b.readUInt16BE(i + 5))
      i += 2 + b.readUInt16BE(i + 2)
    }
  }
}

type Candidate = { item: NativeUserImages['items'][number]; image: ImageContent }
async function derivePixels(candidates: Candidate[], check: () => void, jpeg?: HistoryJpegEncoder, full = false) {
  for (const { item, image } of candidates) {
    if (!(NATIVE_ATTACHMENT_PREVIEW_MIME_TYPES as readonly string[]).includes(image.mimeType)
      || (image.mimeType !== 'image/png' && !jpeg)) continue
    check()
    try {
      const encode = full && !jpeg && image.mimeType === 'image/png'
        ? async (bytes: Uint8Array) => encodeNativePreviewPng(await decodeNativePreviewPng(bytes)) : jpeg
      const thumbnail = await deriveNativeAttachmentThumbnail(image, check, async raster => {
        const ordinary = await encodeNativePreviewPng(raster)
        // A canonical PNG still needs a distinct derivative, never its original bytes.
        return Buffer.from(ordinary).toString('base64') === image.data ? encodeNativePreviewPng(raster, 1) : ordinary
      }, encode)
      if (full && image.mimeType === 'image/png' && thumbnail.data === image.data) {
        const raster = await decodeNativePreviewPng(Buffer.from(image.data, 'base64'))
        for (const level of [1, 0]) {
          thumbnail.data = Buffer.from(await encodeNativePreviewPng(raster, level)).toString('base64')
          if (thumbnail.data !== image.data) break
        }
        check()
      }
      if (image.mimeType !== 'image/png' || thumbnail.data !== image.data) item.thumbnail = thumbnail
    } catch { check() } // Keep the exact slot when the codec is unavailable.
  }
}

/** Encode only the selected SDK row admitted by the byte packer. The complete
 * receipt stays with the row even when its pixels need several physical frames. */
export async function historyImageField(entry: SessionEntry, slot: WireEntry, timing: TurnTiming | null | undefined,
  link: HistoryToolLink | undefined, edited: ReadonlySet<string>, check: () => void, jpeg?: HistoryJpegEncoder,
  assistantPrivacy?: HistoryAssistantImagePrivacy, checkpoint?: HistoryCheckpoint, deferToolPixels = false, layoutOnly = false, imagePart?: number): Promise<string | undefined> {
  if (entry.type !== 'message' || slot.type === '_oneiron_omitted' || edited.has(entry.id)) return
  if (slot.message?.role === 'toolResult') {
    if (!link || !Object.is(entry.message, link.result) || edited.has(link.assistantEntryId)) return
    const tool = historyToolImageCandidates(link, assistantPrivacy)
    if (!tool) return
    if (!deferToolPixels) await derivePixels(imagePart === undefined ? tool.candidates
      : tool.candidates.filter(({ item }) => item.partIndex === imagePart), check, jpeg, imagePart !== undefined)
    return `,"${NATIVE_TOOL_IMAGES}":${JSON.stringify(tool.receipt)}`
  }
  const original = entry.message
  const content = userContent(original)
  if (!Array.isArray(content)) return
  const receipt: NativeUserImages = { version: 1, items: [], omitted: 0 }
  const candidates: Candidate[] = []
  for (const [partIndex, part] of content.entries()) {
    const pause = checkpoint?.(); if (pause) await pause
    if (imagePart !== undefined && imagePart !== partIndex) continue
    const image = userImage(part)
    if (!image) continue
    const item = { partIndex, thumbnail: null, ...(layoutOnly ? previewSize(image) : undefined) }
    receipt.items.push(item)
    candidates.push({ item, image })
  }
  if (!candidates.length) return
  if (!layoutOnly) await derivePixels(candidates, check, jpeg, imagePart !== undefined)
  if (slot.message) return `,"${NATIVE_USER_IMAGES}":${JSON.stringify(receipt)}`
  // Image-only messages retain their real SDK position, identity and clock.
  return `,"message":${JSON.stringify({ role: 'user', content: [],
    ...(typeof original.timestamp === 'number' ? { timestamp: original.timestamp } : {}),
    ...(timing === undefined ? {} : { _oneironTurnTiming: timing }), [NATIVE_USER_IMAGES]: receipt })}`
}
