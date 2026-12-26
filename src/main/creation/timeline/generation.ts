import { randomUUID } from 'node:crypto'
import type { Keyframe, Sequence, Shot, Track } from '../../../shared/creation'
import { ai } from '../lanes'
import { resizeResult } from '../trim'
import { frame, item, snapDuration, type Args } from './validation'

type HeadTrim = NonNullable<Track['headTrim']>

/** Edit and remap every stored mark, including the hidden head. Playback uses only the public arrays. */
export function trackMarks({ headTrim, shots, frames, cues }: Track) {
  return {
    shots: [...headTrim?.shots ?? [], ...shots ?? []],
    frames: [...headTrim?.frames ?? [], ...frames ?? []],
    cues: [...headTrim?.cues ?? [], ...cues ?? []]
  }
}

/** Partition local frames at cuts, including an implicit opening when compiling an unfinished draft. */
export function shotPlan(track: Track): (Shot & { end: number; duration: number; frames: Keyframe[] })[] {
  const frames = (track.frames ?? []).filter(f => f.at >= 0 && f.at < track.duration).sort((a, b) => a.at - b.at)
  const shots = (track.shots ?? []).filter(s => s.start >= 0 && s.start < track.duration).sort((a, b) => a.start - b.start)
  if (track.duration && shots[0]?.start !== 0) shots.unshift({ id: '', start: 0, prompt: '' })
  let i = 0
  return shots.map((shot, index) => {
    const end = shots[index + 1]?.start ?? track.duration
    const first = i
    while (i < frames.length && frames[i].at < end) i++
    return { ...shot, end, duration: end - shot.start, frames: frames.slice(first, i) }
  })
}

/** Local preview includes frames omitted from submission. A cut owns the frame at its start. */
export function previewFrame(track: Track, at: number): Keyframe | undefined {
  if (at < 0 || at >= track.duration) return
  const shot = shotPlan(track).find(s => at < s.end)
  return shot?.frames.findLast(f => f.at <= at)
}

export function modelDurations(track: Track) {
  if (track.mode === 'tts' || track.mode === 'sfx') return
  const spec = track.modelSpec
  if (spec?.model !== track.model || !spec?.durations?.length) return
  if (spec.mode === 't2v' && (track.mode === 'animatic' || track.director?.assetIds?.length
    || track.shots?.some(s => s.start < track.duration && s.assetIds?.length)
    || track.frames?.some(f => f.at < track.duration && (f.submit || f.assetIds?.some(id => id !== f.assetId))))) return
  return spec.durations
}

export function durationSteps(track: Track, snap: Args['snap']) {
  if (snap === false || Array.isArray(snap)) return snap
  return modelDurations(track) ?? (track.model || track.mode === 'tts' || track.mode === 'sfx' ? false : snap)
}

export function resize(seq: Sequence, track: Track, args: Args) {
  if (!ai(track)) throw new Error('请选择要裁切的片段')
  const duration = snapDuration(seq, frame(args.duration, 1), durationSteps(track, args.snap))
  const delta = track.duration - duration
  if (args.head) track.start = frame(track.start + delta)
  // Right trims leave all marks in place, including those beyond the end.
  if (args.scale || args.head) {
    resizeResult(track, duration, args.scale)
    const marks = trackMarks(track), hidden: HeadTrim = {}
    const scale = (at: number) => Math.round(at * duration / track.duration)
    const position = (at: number) => {
      if (!args.scale) return at - delta
      if (at < 0) return Math.min(-1, scale(at))
      return at < track.duration ? Math.min(duration - 1, scale(at)) : scale(at)
    }
    if (track.shots) {
      // Continue the shot spanning the new head. Only its original start is hidden,
      // so edits to the visible direction survive another trim or extension.
      const opening = track.shots.find(s => s.start === 0)
      if (opening && track.headTrim?.opening !== undefined) opening.start = track.headTrim.opening
      const shots = marks.shots.sort((a, b) => a.start - b.start)
      for (const shot of shots) shot.start = position(shot.start)
      const openingCut = shots.findIndex(s => s.start === 0)
      const count = openingCut >= 0 ? openingCut : shots.findLastIndex(s => s.start < 0)
      if (count > 0) hidden.shots = shots.splice(0, count)
      if (shots[0]?.start < 0) {
        hidden.opening = shots[0].start
        shots[0].start = 0
      }
      track.shots = shots
    }
    function shift<T extends { at: number; duration?: number }>(marks: T[]) {
      const before: T[] = [], visible: T[] = []
      for (const mark of marks) {
        const at = position(mark.at)
        if (args.scale && mark.duration !== undefined) mark.duration = Math.max(1, scale(mark.at + mark.duration) - at)
        mark.at = at
        if (at < 0) before.push(mark)
        else visible.push(mark)
      }
      return [before.length ? before : undefined, visible] as const
    }
    if (track.frames) [hidden.frames, track.frames] = shift(marks.frames)
    if (track.cues) [hidden.cues, track.cues] = shift(marks.cues)
    if (hidden.shots || hidden.frames || hidden.cues || hidden.opening !== undefined) track.headTrim = hidden
    else delete track.headTrim
  }
  track.duration = duration
}

export function mark<T extends { id: string }>(items: T[], op: string, args: Partial<T>, defaults: Omit<T, 'id'>, position: keyof T) {
  if (op.endsWith('.remove')) {
    const value = item(items, args.id, '标记')
    items.splice(items.indexOf(value), 1)
    return
  }
  const old = items.find(m => m.id === args.id) ?? items.find(m => (!args.id || op === 'shot.set') && m[position] === args[position])
  if (old) Object.assign(old, args)
  else items.push({ ...defaults, id: args.id ?? randomUUID(), ...args } as T)
}
