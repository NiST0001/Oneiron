import { createHash, randomUUID } from 'node:crypto'
import { mkdir, rename, rm, stat } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import type { OpenProject } from '../../shared/creation'
import { decoderArgs } from './color'
import { runMedia } from './programs'
import { sourceFrame } from './retime'

export interface ClipThumbnails {
  file: string
  count: number
  order: number[]
  width: number
  height: number
}

/** One cached contact sheet for a timeline clip, sampled along its retimed source clock. */
export async function renderClipThumbnails(open: OpenProject, sequenceId: string, trackId: string,
  clipId: string, requested: unknown, requestedWidth: unknown, requestedHeight: unknown): Promise<ClipThumbnails> {
  const sequence = open.project.sequences.find(item => item.id === sequenceId)
  const track = sequence?.tracks.find(item => item.id === trackId)
  const clip = track?.clips.find(item => item.id === clipId)
  if (!sequence || !track || !clip) throw new Error('找不到时间线片段')
  const asset = open.project.assets.find(item => item.id === clip.assetId)
  if (!asset || asset.kind !== 'video') throw new Error('仅视频片段生成缩略图')
  const count = Math.max(1, Math.min(24, Math.floor(Number(requested)) || 1))
  const width = Math.max(2, Math.min(1920, Math.floor(Number(requestedWidth)) || 128))
  const height = Math.max(2, Math.min(1080, Math.floor(Number(requestedHeight)) || 72))
  if (clip.duration < 1) throw new Error('片段时长不足')
  const rate = sequence.fps / sequence.fpsDen
  const timelineFrames = Array.from({ length: count }, (_, i) => {
    const local = Math.min(clip.duration - 1, Math.floor(i * clip.duration / count))
    return Math.max(0, sourceFrame(clip, local))
  })
  const unique = [...new Set(timelineFrames)].sort((a, b) => a - b)
  const order = timelineFrames.map(frame => unique.indexOf(frame))
  const source = resolve(dirname(open.entry.file), asset.path)
  const stamp = await stat(source).catch(() => undefined)
  if (!stamp?.isFile()) throw new Error('找不到视频原件')
  const cacheKey = createHash('sha256').update(JSON.stringify({
    source, stamp: [stamp.size, stamp.mtimeMs, stamp.ctimeMs, stamp.ino],
    fps: [sequence.fps, sequence.fpsDen], frames: unique, width, height,
  })).digest('hex')
  const cache = resolve(dirname(open.entry.file), 'Cache', 'Thumbnails')
  await mkdir(cache, { recursive: true })
  const file = resolve(cache, `${cacheKey}.png`)
  if (!(await stat(file).catch(() => undefined))?.size) {
    const temporary = resolve(cache, `${randomUUID()}.tmp`)
    const first = unique[0]
    const seek = Math.max(0, (first - 0.5) / rate)
    const relative = unique.map(frame => frame - first)
    const select = `select='${relative.map(frame => `eq(n\\,${frame})`).join('+')}'`
    const filters = [
      `fps=${sequence.fps}/${sequence.fpsDen}:start_time=0`,
      select,
      'setpts=N',
      `scale=${width}:${height}:force_original_aspect_ratio=decrease`,
      `pad=${width}:${height}:(ow-iw)/2:(oh-ih)/2:black`,
      'setsar=1',
      `tile=${unique.length}x1`,
    ].join(',')
    const args = [
      '-nostdin', '-v', 'error', '-protocol_whitelist', 'file',
      ...decoderArgs(asset.videoDecoder),
      '-ss', seek.toFixed(6), '-i', `file:${source}`,
      '-vf', filters, '-frames:v', '1', '-c:v', 'png', '-pix_fmt', 'rgb24',
      '-f', 'image2', '-update', '1', `file:${temporary}`,
    ]
    try {
      const result = await runMedia('ffmpeg', dirname(open.entry.file), args)
      if (!result || result.spawnNotExecuted || result.spawnError || result.exitCode !== 0) {
        throw new Error('生成片段缩略图需要本机 FFmpeg')
      }
      await rename(temporary, file)
    } catch (error) {
      await rm(temporary, { force: true })
      throw error
    }
  }
  return { file, count: unique.length, order, width, height }
}
