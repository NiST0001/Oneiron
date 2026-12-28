import { desktopAttachmentMimeType } from '../../../../shared/desktop-protocol/native-attachments'
import type { ChannelMedia } from '../adapter'

type ImageResult = { file?: string; url?: string; file_name?: string; base64?: string }

// QQ often labels animated images as .jpg or returns an opaque cache key.
function image(bytes: Buffer, hint: string) {
  const header = bytes.toString('latin1', 0, 12)
  const mime = header.startsWith('GIF8') ? 'image/gif'
    : header.startsWith('\x89PNG') ? 'image/png'
    : header.startsWith('\xff\xd8\xff') ? 'image/jpeg'
    : header.slice(8) === 'WEBP' ? 'image/webp' : hint
  if (!bytes.length || !mime.startsWith('image/') || /^\s*</.test(header) && mime !== 'image/svg+xml') throw new Error('OneBot 11 image unavailable')
  return { bytes, mime }
}

export async function imageContent(item: ChannelMedia, signal: AbortSignal, lookup: (file: string) => Promise<ImageResult>) {
  const download = async (url: string) => {
    const response = await fetch(url, { signal })
    const type = response.headers.get('content-type')?.split(';')[0]
    if (!response.ok || type?.startsWith('text/') || type === 'application/json') {
      await response.body?.cancel()
      throw new Error(`Channel image HTTP ${response.status}`)
    }
    return image(Buffer.from(await response.arrayBuffer()), item.mime)
  }
  if (item.url) {
    try { return await download(item.url) } catch (error) {
      if (!item.fileId || signal.aborted) throw error
    }
  }
  signal.throwIfAborted()
  const result = await lookup(item.fileId!)
  const data = result.file?.startsWith('base64://') ? result.file.slice(9) : result.base64
  if (data) return image(Buffer.from(data, 'base64'), desktopAttachmentMimeType(result.file_name ?? '') ?? item.mime)
  const url = [result.url, result.file].find(value => value && /^(?:https?:)?\/\//i.test(value))
  if (!url) throw new Error('OneBot 11 get_image returned no image')
  return download(url.startsWith('//') ? 'https:' + url : url)
}
