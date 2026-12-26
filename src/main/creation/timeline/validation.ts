import { randomUUID } from 'node:crypto'
import { isDeepStrictEqual } from 'node:util'
import type { Asset, AudioCue, Clip, Keyframe, Sequence, Shot, Track } from '../../../shared/creation'
import { ai, laneKind, lanes, sources } from '../lanes'
import { retimePlan } from '../retime'
import { editable, type Trim } from '../trim'

type Rate = Pick<Sequence, 'fps' | 'fpsDen'>
export type Assets = Map<string, Asset>
export type Args = Partial<Track & Shot & Keyframe & AudioCue> & Trim & {
  trackId?: string; targetTrackId?: string; index?: number; clipId?: string; ids?: string[]; snap?: boolean | number[]; scale?: boolean; head?: boolean
}
export const names = { video: '视频', image: '图像', audio: '音频', aiVideo: 'AI 视频', aiAudio: 'AI 音频' }

export function secondsToFrames(rate: Rate, seconds: number): number {
  return Math.round(seconds * rate.fps / rate.fpsDen)
}
export function framesToSeconds(rate: Rate, frames: number): number {
  return frames * rate.fpsDen / rate.fps
}

export function frame(value: unknown, minimum = 0): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < minimum) throw new Error(`帧数须为大于等于 ${minimum} 的整数`)
  return value
}

// Snap once in seconds, then convert the chosen duration back to frames. A rounded one-second step would drift at 30000/1001.
export function snapDuration(rate: Rate, duration: number, snap: number[] | boolean = true): number {
  frame(duration, 1)
  if (snap === false) return duration
  const seconds = framesToSeconds(rate, duration)
  const nearest = Array.isArray(snap) && snap.length
    ? snap.reduce((best, n) => Math.abs(n - seconds) < Math.abs(best - seconds) ? n : best)
    : Math.max(1, Math.round(seconds))
  return frame(secondsToFrames(rate, nearest), 1)
}

export function item<T extends { id: string }>(items: T[] | Map<string, T>, id: unknown, name: string): T {
  const found = Array.isArray(items) ? items.find(value => value.id === id) : items.get(id as string)
  if (!found) throw new Error(`找不到${name}：${id}`)
  return found
}

// The renderer resamples before trimming. Source fps never changes a sequence-frame in/out point.
export function mediaFrames(seq: Sequence, asset: Asset) {
  return Math.max(1, secondsToFrames(seq, asset.duration ?? 5))
}

function checkTiming(clip: Clip) {
  frame(clip.start); frame(clip.duration, 1)
  if (!Number.isFinite(clip.offset) || clip.offset < 0) throw new Error('源入点须为大于等于 0 的帧数')
}

export function checkRange(seq: Sequence, asset: Asset, clip: Clip) {
  checkTiming(clip)
  const end = retimePlan(clip).sourceEnd
  if (asset.kind !== 'image' && asset.duration !== undefined && end > mediaFrames(seq, asset) + 1e-9) {
    throw new Error(`片段超出素材时长：${asset.name}，可用源范围 0–${mediaFrames(seq, asset) - 1} 帧，当前需要到第 ${Math.ceil(end) - 1} 帧`)
  }
}

export function normalize(track: Track) {
  track.id ||= randomUUID()
  track.name ||= names[track.kind]
  track.start = frame(track.start ?? 0)
  track.clips ??= []
  if (!ai(track)) {
    track.clips.sort((a, b) => a.start - b.start)
    const blocks = track.generations ?? []
    for (const block of blocks) {
      if (!ai(block) || laneKind(block.kind) !== laneKind(track.kind)) throw new Error('生成片段与轨道类型不匹配')
      normalize(block)
    }
    blocks.sort((a, b) => a.start - b.start)
    if (track.clips.length || blocks.length) {
      track.start = Math.min(track.clips[0]?.start ?? Infinity, blocks[0]?.start ?? Infinity)
      const latest = (end: number, c: Clip | Track) => Math.max(end, c.start + c.duration)
      track.duration = blocks.reduce(latest, track.clips.reduce(latest, 0)) - track.start
    } else {
      // A lane that lost its last clip no longer owns the old in-point.
      // New empty lanes and OTIO gaps may have a deliberate insertion point.
      if (track.duration) track.start = 0
      track.duration = 0
    }
    return
  }
  if (track.clips.length) throw new Error('请把素材和生成片段放在同一层')
  frame(track.duration, 1)
  const spec = track.modelSpec
  if (spec && (spec.model !== track.model || spec.provider && spec.provider !== (track.provider ?? 'jimeng-novel')
    || track.mode === 'animatic' && ['t2v', 'i2v'].includes(spec.mode))) delete track.modelSpec
  track.director ??= { prompt: '' }
  if (track.kind === 'aiAudio') {
    (track.cues ??= []).sort((a, b) => a.at - b.at)
  } else {
    track.frames ??= []
    track.shots ??= []
    track.frames.sort((a, b) => a.at - b.at)
    track.shots.sort((a, b) => a.start - b.start)
    if (track.shots[0]?.start !== 0) track.shots.unshift({ id: randomUUID(), start: 0, prompt: '' })
  }
}

function checkPositions<T>(list: T[], position: (mark: T) => number) {
  let previous = -1
  for (const mark of list) {
    const at = frame(position(mark))
    if (at === previous) throw new Error('两个标记落在同一帧，请调整位置或时长')
    previous = at
  }
}

export function validateSequence(seq: Sequence, byId: Assets) {
  for (const track of sources(seq)) {
    if (track.kind === 'aiVideo') {
      checkPositions(track.shots!, s => s.start)
      checkPositions(track.frames!, f => f.at)
      for (const key of track.frames!) if (byId.get(key.assetId)?.kind !== 'image') throw new Error('请给预览帧选择图片')
    } else if (track.kind === 'aiAudio') {
      for (const cue of track.cues!) {
        frame(cue.at)
        if (cue.duration !== undefined) frame(cue.duration, 1)
      }
    } else {
      for (const clip of track.clips) {
        const asset = byId.get(clip.assetId)
        if (!asset || asset.kind === 'text' || (laneKind(asset.kind) !== laneKind(track.kind) && !(track.kind === 'audio' && asset.kind === 'video' && asset.audioStreams))) {
          throw new Error('片段素材与轨道类型不匹配')
        }
        if (clip.speed !== undefined || clip.speedKeys?.length) checkRange(seq, asset, clip)
        else checkTiming(clip)
      }
    }
  }
}

// A full save or a rebased edit must respect the same locks as individual cuts.
// Visibility and audio monitoring remain available on a locked lane.
export function checkTrackLocks(previous: Sequence, next: Sequence) {
  const content = ({ hidden, muted, solo, locked, ...rest }: Track) => rest
  const locked = lanes(previous).tracks.filter(t => t.locked)
  if (!locked.length) return
  const tracks = new Map(lanes(next).tracks.map(t => [t.id, t]))
  for (const old of locked) {
    const track = tracks.get(old.id)
    if (track?.locked === false) continue
    if (!track || !isDeepStrictEqual(content(old), content(track))) editable(old)
  }
}
