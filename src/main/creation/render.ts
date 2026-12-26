import { randomUUID } from 'node:crypto'
import { mkdir } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import type { Asset, OpenProject, Sequence } from '../../shared/creation'
import { render, type RenderProgress } from './render/file'
import { cachedMonitor, cachedPoster, type MonitorTarget, type PlaybackRange } from './render/cache'
import { videoEncoding } from './encode'
import { sources } from './lanes'
import { audioPlan } from './render/audio'
import { inputs, localSequence, prepare, renderSource, sequenceFor, type RenderSource } from './render/inputs'
import { monitorSize, picturePlan } from './render/picture'

export { livePlan } from './render/live'
export { liveAudioPlan, renderSound } from './render/audio'
export type { RenderProgress } from './render/file'

function filePlan(source: RenderSource, sequence: Sequence, target?: MonitorTarget, options?: Record<string, unknown>) {
  const plan = prepare(sequence, options, typeof target === 'number' ? target : undefined)
  const { out } = plan
  const { cwd } = source
  const bank = inputs(source)
  const { sources, decoders } = bank
  const args: string[] = []
  // File renders share one demuxer per asset, with picture inputs numbered first.
  const video = out.audioOnly ? undefined : picturePlan(plan, bank)
  const stereo = audioPlan(plan, bank)
  const hasAudio = stereo.length > 0
  const graph = video?.graph ?? []
  graph.push(...bank.clock(), ...stereo)
  if (!video) {
    args.push('-filter_complex', graph.join(';'), '-map', '[stereo]', '-c:a', 'pcm_s24le', '-f', 'wav')
    return { cwd, args, sources, decoders, hasAudio, total: out.end - out.start, audioFps: sequence.fps / sequence.fpsDen }
  }
  const { picture, output, total } = video
  const encoding = target === 'playback' ? videoEncoding({ ...out, ...monitorSize(sequence) }, 'bt709')
    : videoEncoding(out, options?.colorSpace)
  output.push(...encoding.filters)
  if (output.length) graph.push(`${picture}${output.join(',')}[picture]`)
  args.push('-filter_complex', graph.join(';'), '-map', output.length ? '[picture]' : picture)
  if (typeof target !== 'number') {
    args.push(...encoding.args)
    if (target === 'playback') args.push('-preset', 'veryfast', '-g', String(Math.ceil(sequence.fps / sequence.fpsDen)), '-f', 'mp4')
    if (hasAudio) args.push('-map', '[stereo]', '-c:a', 'aac')
  } else {
    args.push('-frames:v', '1', '-abort_on', 'empty_output', '-c:v', 'png', '-pix_fmt', 'rgb24',
      '-compression_level', '1', '-f', 'image2', '-update', '1')
  }
  return { cwd, args, sources, decoders, hasAudio, total, pngSequence: out.codec === 'png_sequence' }
}

export function planExport(open: OpenProject, sequenceId: string, options: Record<string, unknown>, assets?: ReadonlyMap<string, Asset>) {
  const source = renderSource(open, assets)
  const plan = filePlan(source, localSequence(source, sequenceFor(open, sequenceId)), undefined, options)
  return { sources: plan.sources, run: (file: string, progress?: RenderProgress) => render(plan, file, '导出', progress) }
}

export async function renderSequence(open: OpenProject, sequenceId: string, file: string, options?: Record<string, unknown>, onProgress?: RenderProgress): Promise<void> {
  await planExport(open, sequenceId, options ?? {}).run(file, onProgress)
}

// The card grid can show more than eight videos at once. Share identical compositions
// across edits and undo, independently of the monitor's rolling preview cache.
export async function renderPoster(open: OpenProject, cut: Sequence, frame: number) {
  const source = renderSource(open)
  const plan = filePlan(source, localSequence(source, cut), frame, monitorSize(cut, 1, 384))
  return cachedPoster(plan)
}

async function monitor(open: OpenProject, sequenceId: string, target: MonitorTarget, progress?: RenderProgress, range?: PlaybackRange) {
  const source = renderSource(open)
  const sequence = localSequence(source, sequenceFor(open, sequenceId))
  const plan = filePlan(source, sequence, target, range)
  const file = await cachedMonitor(plan, open, sequenceId, target, progress, range)
  return { file, hasAudio: plan.hasAudio }
}

export async function renderPreview(open: OpenProject, sequenceId: string, frame: number): Promise<string> {
  return (await monitor(open, sequenceId, frame)).file
}

export async function renderPlayback(open: OpenProject, sequenceId: string, progress?: RenderProgress, range?: PlaybackRange): Promise<{ file: string; hasAudio: boolean }> {
  return monitor(open, sequenceId, 'playback', progress, range)
}

export async function renderAnimatic(open: OpenProject, sequenceId: string, trackId: string): Promise<string> {
  const sequence = sequenceFor(open, sequenceId)
  const track = sources(sequence).find(item => item.id === trackId && item.kind === 'aiVideo')
  if (!track) throw new Error('找不到要预演的生成片段')
  const cache = resolve(dirname(open.entry.file), 'Cache')
  const file = resolve(cache, `animatic-${randomUUID()}.mp4`)
  await mkdir(cache, { recursive: true })
  await render(filePlan(renderSource(open), { ...sequence, compositions: [], captions: [], tracks: [{ ...track, start: 0, hidden: false, preview: true }] }), file)
  return file
}
