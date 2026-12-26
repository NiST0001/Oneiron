import { dirname, resolve } from 'node:path'
import type { Asset, Clip, OpenProject, Sequence, Track } from '../../../shared/creation'
import { clockPins } from '../retime'
import { exportSettings } from '../encode'
import { localFrames } from '../lanes'
import { compose, trackClips } from '../compositions'

export function renderSource(open: OpenProject, assets: ReadonlyMap<string, Asset> = new Map(open.project.assets.map(a => [a.id, a]))) {
  return { open, assets, cwd: dirname(open.entry.file) }
}

export type RenderSource = ReturnType<typeof renderSource>
export type Inputs = ReturnType<typeof inputs>
export type Plan = ReturnType<typeof prepare>

export function sequenceFor(open: OpenProject, id: string): Sequence {
  const sequence = open.project.sequences.find(item => item.id === id)
  if (!sequence) throw new Error('找不到要导出的视频')
  return sequence
}

function timeline(sequence: Sequence, frame?: number, audioTrackId?: unknown) {
  const video: Clip[] = [], audio: Clip[] = []
  const isAudio = (track: Track) => track.kind === 'audio' || track.kind === 'aiAudio'
  const solo = sequence.tracks.some(track => isAudio(track) && track.solo)
  if (audioTrackId !== undefined && !sequence.tracks.some(t => isAudio(t) && t.id === audioTrackId)) throw new Error('找不到要导出的音轨')
  let length = 0
  // Overlay the top row last. Muting a sound or hiding a layer keeps the cut's timing.
  for (const track of sequence.tracks.toReversed()) {
    if (!track.clips.length || track.generations?.length) length = Math.max(length, track.start + track.duration)
    for (const clip of trackClips(track)) {
      length = Math.max(length, clip.start + clip.duration)
      if (isAudio(track)) {
        const audible = audioTrackId === undefined ? !track.muted && (!solo || track.solo) : track.id === audioTrackId
        if (frame === undefined && audible) audio.push(clip)
      } else if (!track.hidden && (frame === undefined || (clip.start <= frame && frame < clip.start + clip.duration))) {
        video.push(clip)
      }
    }
  }
  if (!length) throw new Error('时间线为空')
  if (frame !== undefined && (!Number.isSafeInteger(frame) || frame < 0 || frame >= length)) throw new Error('预览帧超出时间线')
  return { video, audio, length: frame === undefined ? length : 1 }
}

export function inputs({ cwd, assets }: RenderSource) {
  const decoders: Asset['videoDecoder'][] = []
  const seeks: number[] = []
  const sources: string[] = [], indices = new Map<string, number>()
  const unused = new Map<string, string>()
  function input(assetId: string, stream = 'V:0') {
    const asset = assets.get(assetId)
    if (!asset) throw new Error(`找不到素材：${assetId}`)
    let index = indices.get(asset.id)
    if (index === undefined) {
      index = sources.length
      indices.set(asset.id, index)
      sources.push(resolve(cwd, asset.path))
      if (asset.videoDecoder) decoders[index] = asset.videoDecoder
      for (const [pin, sink] of clockPins(asset.path, index, asset.kind === 'video', asset.audioStreams ?? 0)) unused.set(pin, sink)
    }
    unused.delete(`${index}:${stream}`)
    return { index, asset }
  }
  return { sources, input, decoders, seeks, clock: () => Array.from(unused, ([pin, sink]) => `[${pin}]${sink}`) }
}

export function localSequence({ open, assets }: RenderSource, sequence: Sequence) {
  // Local preview and export include all marks. A provider reference only includes submitted images.
  const tracks = sequence.tracks.map(localFrames)
  return compose(open.project, { ...sequence, tracks }, assets)
}

export function prepare(sequence: Sequence, options: Record<string, unknown> = {}, target?: number | 'live') {
  const frame = typeof target === 'number' ? target : undefined
  const cut = timeline(sequence, frame, options.codec === 'wav' ? options.audioTrackId : undefined)
  const out = exportSettings(sequence, cut.length, options)
  return { sequence, cut, out, frame, live: target === 'live' }
}
