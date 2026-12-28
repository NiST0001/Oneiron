import { createWriteStream } from 'node:fs'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { extname, join } from 'node:path'
import { pipeline } from 'node:stream/promises'
import { DESKTOP_ATTACHMENT_TYPES, desktopAttachmentMimeType } from '../../../shared/desktop-protocol/native-attachments'
import type { ChannelMedia } from './adapter'

export interface QQAttachment {
  url?: string
  filename?: string
  content_type?: string
  voice_wav_url?: string
}

const types = new Map(Object.entries(DESKTOP_ATTACHMENT_TYPES))
const extensions = new Map<string, string>()
for (const [ext, mime] of types) if (!extensions.has(mime)) extensions.set(mime, ext)
const aliases = new Map(Object.entries({
  'image/jpg': 'image/jpeg', 'audio/mp3': 'audio/mpeg', 'audio/x-wav': 'audio/wav', 'audio/m4a': 'audio/mp4'
}))

function mimeType(value?: string | null) {
  const mime = value?.split(';', 1)[0]?.trim().toLowerCase() ?? ''
  return aliases.get(mime) ?? (extensions.has(mime) ? mime : undefined)
}

const generic = new Map(Object.entries({ image: 'image/jpeg', voice: 'audio/silk', video: 'video/mp4' }))

export function qqMedia(attachments: QQAttachment[]) {
  const media: ChannelMedia[] = []
  for (const item of attachments) {
    // QQ may supply a decoded WAV alongside the original SILK voice message.
    const wav = item.voice_wav_url?.trim()
    const source = wav || item.url?.trim()
    if (!source) continue
    const url = /^https?:\/\//i.test(source) ? source : `https://${source.replace(/^\/\//, '')}`
    const path = url.split(/[?#]/, 1)[0]!
    const mime = wav ? 'audio/wav' : mimeType(item.content_type)
      ?? types.get(extname(item.filename ?? '').slice(1).toLowerCase())
      ?? types.get(extname(path).slice(1).toLowerCase())
      ?? generic.get(item.content_type ?? '')
    if (!mime) continue
    const name = wav ? 'voice.wav' : item.filename || `attachment.${extensions.get(mime)}`
    media.push({ url, name, mime })
  }
  return media
}

export function qqMediaLabel({ mime }: ChannelMedia) {
  if (mime.startsWith('image/')) return mime === 'image/gif' ? '[GIF]' : '[图片]'
  if (mime.startsWith('audio/')) return '[语音]'
  return mime.startsWith('video/') ? '[视频]' : '[PDF]'
}

export async function withQQMedia<T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[], positions?: number[]) => Promise<T>,
  getFile?: (id: string) => Promise<{ name: string; data: string }>,
  resolveMedia?: (item: ChannelMedia) => Promise<{ bytes: Buffer; mime: string }>): Promise<T> {
  signal.throwIfAborted()
  if (!media.length) return use([])
  const dir = await mkdtemp(join(tmpdir(), 'oneiron-qq-'))
  try {
    const files: string[] = [], positions: number[] = []
    for (const [index, item] of media.entries()) {
      positions.push(index)
      if (resolveMedia && (item.mime.startsWith('image/') || !item.url)) {
        // An expired embedded picture must not discard the surrounding conversation.
        const image = await resolveMedia(item).catch(error => {
          if (item.author === undefined || signal.aborted) throw error
          return undefined
        })
        if (!image) { positions.pop(); continue }
        const { bytes, mime } = image
        const file = join(dir, `${files.length + 1}.${extensions.get(mime)}`)
        await writeFile(file, bytes, { signal })
        files.push(file)
        continue
      }
      if (item.fileId && getFile) {
        const { name, data } = await getFile(item.fileId)
        const ext = extensions.get(desktopAttachmentMimeType(name) ?? item.mime)
        if (!ext) continue
        const file = join(dir, `${files.length + 1}.${ext}`)
        await writeFile(file, data, { encoding: 'base64', signal })
        files.push(file)
        continue
      }
      const response = await fetch(item.url, { signal })
      if (!response.ok || !response.body) {
        await response.body?.cancel()
        throw new Error(`Channel media HTTP ${response.status}`)
      }
      const mime = mimeType(response.headers.get('content-type')) ?? item.mime
      const file = join(dir, `${files.length + 1}.${extensions.get(mime)}`)
      await pipeline(response.body, createWriteStream(file), { signal })
      files.push(file)
    }
    signal.throwIfAborted()
    return await (positions.length === media.length ? use(files) : use(files, positions))
  } finally {
    await rm(dir, { recursive: true, force: true })
  }
}
