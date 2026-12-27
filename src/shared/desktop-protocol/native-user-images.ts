import type { NativeAttachmentPreviewResponse } from './native-attachment-preview'

export const NATIVE_USER_IMAGES = '_oneironUserImages'

/** Display-only receipt on a verified native history page's user message. */
export interface NativeUserImages {
  version: 1
  items: Array<{
    /** Zero-based index in the original SDK content array, before text projection. */
    partIndex: number
    /** First-paint dimensions in thumbnail pixels. */
    width?: number
    height?: number
    /** Independently generated PNG; null represents unavailable preview pixels. */
    thumbnail: NativeAttachmentPreviewResponse['thumbnail'] | null
  }>
  /** Eligible image blocks whose preview is unavailable. */
  omitted: number
}
