import { mkdir, stat } from 'node:fs/promises'
import { isAbsolute, resolve } from 'node:path'
import type { Asset } from '../../../shared/creation'
import { decoderArgs } from '../color'
import { runMedia } from '../programs'

export type RenderProgress = (frame: number, total: number) => void

export interface FilePlan {
  cwd: string
  sources: string[]
  decoders: Asset['videoDecoder'][]
  args: string[]
  total: number
  audioFps?: number
  pngSequence?: boolean
}

// Bind input paths at execution time so queued exports can pin their own copies.
export function renderArgs({ sources, decoders, args }: FilePlan) {
  const inputs = ['-nostdin', '-v', 'error', '-n']
  for (const [i, source] of sources.entries()) inputs.push('-protocol_whitelist', 'file', ...decoderArgs(decoders[i]), '-i', `file:${source}`)
  return [...inputs, ...args]
}

export async function render(plan: FilePlan, file: string, action = '导出', onProgress?: RenderProgress): Promise<void> {
  const { cwd, total, audioFps, pngSequence } = plan
  const args = renderArgs(plan)
  const output = resolve(cwd, file)
  let destination = output
  if (pngSequence) {
    if (!isAbsolute(file)) throw new Error('PNG 序列请填写新目录的绝对路径')
    await mkdir(output)
    // image2 interprets percent signs in the entire path, including the directory.
    destination = resolve(output.replaceAll('%', '%%'), 'frame-%06d.png')
  }
  const progress = onProgress ? ['-nostats', '-progress', 'pipe:1'] : []
  let pending = '', stderr = '', frame = 0
  onProgress?.(frame, total)
  const result = await runMedia('ffmpeg', cwd, [...progress, ...args, `file:${destination}`], ({ stream, text }) => {
    if (stream === 'stderr') { stderr += text; return }
    if (!onProgress) return
    const lines = (pending + text).split('\n')
    pending = lines.pop()!
    for (const line of lines) {
      const match = (audioFps ? /^out_time_us=(\d+)\s*$/ : /^frame=\s*(\d+)\s*$/).exec(line)
      if (!match) continue
      const next = audioFps ? Math.round(Number(match[1]) * audioFps / 1e6) : Number(match[1])
      if (next <= frame) continue
      frame = Math.min(next, total)
      if (frame < total) onProgress(frame, total)
    }
  })
  if (!result || result.spawnNotExecuted) throw new Error(`${action}需要本机 FFmpeg`)
  if (result.spawnError || result.exitCode !== 0) throw new Error(`FFmpeg ${action}失败：${file}\n${stderr.trim()}`.trimEnd())
  // FFmpeg may report its last frame and progress=end before the muxer and pipes close.
  if (pngSequence) await stat(resolve(output, `frame-${String(total).padStart(6, '0')}.png`))
  else if (onProgress) await stat(output)
  if (frame === total) onProgress?.(frame, total)
}
