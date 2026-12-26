import type { Clip, Sequence, Track } from '../../../shared/creation'
import { entrance } from '../effects'
import { sliceFades } from '../fades'
import { owner } from '../lanes'
import { animationClock, retimePlan, retimeRange } from '../retime'
import { editable, editGroup, members } from '../trim'
import { findClip, frame, targets, text, uniqueId, type Args } from './shared'

function selected(seq: Sequence, args: Args) {
  if (args.action === 'clips.replace' && args.fromAssetId !== undefined) {
    const from = text(args.fromAssetId)
    const clips = seq.tracks.flatMap(t => t.clips.filter(c => c.assetId === from))
    if (!clips.length) throw new Error('时间线中未找到待替换素材')
    return members(seq, clips)
  }
  return members(seq, targets(seq, args).map(t => t.clip))
}

type IsImage = (assetId: string) => boolean

export function split(seq: Sequence, args: Args, isImage: IsImage) {
  const ids = args.markerIds === undefined ? undefined : new Set(Array.isArray(args.markerIds) ? args.markerIds : [])
  const markers = (seq.markers ?? []).filter(m => !ids || ids.has(m.id))
  const times = [...new Set(markers.map(m => m.at))].sort((a, b) => a - b)
  if (!partition(seq, isImage, selected(seq, args), times)) throw new Error('所选片段内没有切分标记')
}

function partition(seq: Sequence, isImage: IsImage, selection: ReturnType<typeof members>, times: number[],
  place: (at: number) => number | undefined = at => at) {
  const used = new Set(seq.tracks.flatMap(t => [t.id, ...(t.generations ?? []).map(g => g.id), ...t.clips.flatMap(c => [c.id, c.link ?? ''])]))
  const links = new Map<string, string>()
  const replacements = new Map<Clip, Clip[]>()
  const changed = new Set<Track>()
  let count = 0
  for (const { track, clip } of selection) {
    const cuts = times.filter(at => at > clip.start && at < clip.start + clip.duration)
    if (!cuts.length && place(clip.start) === clip.start) continue
    editable(track)
    if (clip.link && owner(seq, clip.link)) throw new Error('请先解除生成片段的原声关联')
    const boundaries = [clip.start, ...cuts, clip.start + clip.duration]
    const parts: Clip[] = []
    const image = isImage(clip.assetId)
    for (let i = 0; i < boundaries.length - 1; i++) {
      const at = boundaries[i]
      const start = place(at)
      if (start === undefined) continue
      const first = at - clip.start, last = boundaries[i + 1] - clip.start
      const timing = retimeRange(clip, first, last - first)
      if (image) timing.offset = 0
      const source = parts.length ? structuredClone(clip) : clip
      const part = { ...source, ...timing, ...animationClock(clip, timing.offset, first), ...sliceFades(clip, first, last) }
      if (clip.transition) part.transition = entrance(clip, undefined, first)
      if (parts.length) {
        part.id = uniqueId(used, `${clip.id}-${at}`)
        if (clip.link) {
          const key = `${clip.link}-${at}`
          if (!links.has(key)) links.set(key, uniqueId(used, key))
          part.link = links.get(key)
        }
      }
      part.start = start
      parts.push(part)
    }
    replacements.set(clip, parts)
    changed.add(track)
    count += cuts.length
  }
  for (const track of changed) track.clips = track.clips.flatMap(clip => replacements.get(clip) ?? clip)
  return count
}

type Block = Clip | Track
const blocks = (track: Track): Block[] => [...track.clips, ...track.generations ?? []]
const endOf = (block: Block) => block.start + block.duration

function lane(seq: Sequence, id: unknown) {
  const track = seq.tracks.find(t => t.id === id)
  if (!track) throw new Error('请指定目标轨道 trackId')
  editable(track)
  return track
}

// Groups and source links are independent: a newly paired stream may have no groupId.
function grouped(seq: Sequence, args: Args) {
  const clips = seq.tracks.flatMap(t => t.clips)
  const picks = args.clipIds !== undefined || args.clipId !== undefined
    ? selected(seq, args).map(m => m.clip) : clips.filter(c => c.groupId === text(args.groupId))
  const groups = new Set(picks.map(c => c.groupId).filter(Boolean))
  if (args.groupId !== undefined) groups.add(text(args.groupId))
  const result = members(seq, picks.concat(clips.filter(c => c.groupId && groups.has(c.groupId))))
  if (!result.length) throw new Error('未找到片段组')
  for (const { track, clip } of result) {
    editable(track)
    if (clip.link && owner(seq, clip.link)) throw new Error('请先解除生成片段的原声关联')
  }
  return result
}

export function group(seq: Sequence, args: Args) {
  const picks = grouped(seq, args)
  if (args.action === 'clips.ungroup') {
    for (const { clip } of picks) delete clip.groupId
    return
  }
  if (picks.length < 2) throw new Error('请选择至少两个片段')
  const used = new Set(seq.tracks.flatMap(t => t.clips.map(c => c.groupId ?? '')))
  const id = args.groupId === undefined ? uniqueId(used, `group-${picks[0].clip.id}`) : text(args.groupId)
  for (const { clip } of picks) clip.groupId = id
}

// Resolve all shifts against the same snapshot. Each linked stream moves once, even
// when both lanes participate. Grouped clips keep their relative positions.
function shift(seq: Sequence, moves: Map<Block, number>) {
  const byGroup = new Map<string, number>(), byLink = new Map<string, number>()
  function plan(block: Block, delta: number) {
    const link = 'kind' in block ? block.id : block.link
    const group = 'kind' in block ? undefined : block.groupId
    if (group) byGroup.set(group, delta)
    if (link) byLink.set(link, delta)
    moves.set(block, delta)
  }
  for (const [block, delta] of moves) plan(block, delta)
  for (const track of seq.tracks) for (const c of track.clips) {
    if (c.groupId && byGroup.has(c.groupId)) plan(c, byGroup.get(c.groupId)!)
  }
  for (const track of seq.tracks) for (const block of blocks(track)) {
    const link = 'kind' in block ? block.id : block.link
    const delta = (link ? byLink.get(link) : undefined) ?? moves.get(block)
    if (delta) {
      editable(track)
      block.start = frame(block.start + delta)
    }
  }
}

export function closeGaps(seq: Sequence, args: Args) {
  const track = lane(seq, args.trackId)
  const items = blocks(track).sort((a, b) => a.start - b.start)
  const ends = new Map<string, number>()
  for (const b of items) if (!('kind' in b) && b.groupId) ends.set(b.groupId, Math.max(ends.get(b.groupId) ?? 0, endOf(b)))
  let cursor = frame(args.start ?? 0), removed = 0
  const moves = new Map<Block, number>()
  for (const b of items) {
    removed += Math.max(0, b.start - cursor)
    cursor = Math.max(cursor, !('kind' in b) && b.groupId ? ends.get(b.groupId)! : endOf(b))
    if (removed) moves.set(b, -removed)
  }
  shift(seq, moves)
}

// `at` is in the resulting timeline, after lifting an existing selection.
export function insert(seq: Sequence, args: Args, isImage: IsImage) {
  const at = frame(args.at)
  const picks = args.assetId === undefined ? grouped(seq, args) : []
  const pictures = picks.filter(p => p.track.kind === 'video')
  const paired = new Set(pictures.map(p => p.clip.link).filter(Boolean))
  const primary = picks.filter(p => !p.clip.link || p.track.kind === 'video' || !paired.has(p.clip.link))
  const target = args.trackId === undefined ? undefined : lane(seq, args.trackId)
  const destinations = target ? [target] : [...new Set(primary.map(p => p.track))]
  if (!destinations.length) throw new Error('请指定插入轨道 trackId')
  const picked = new Set<Block>(picks.map(p => p.clip))
  const first = picks.length ? Math.min(...picks.map(p => p.clip.start)) : at
  const duration = picks.length ? Math.max(...picks.map(p => endOf(p.clip))) - first : frame(args.duration)
  if (!duration) throw new Error('请指定正整数帧时长 duration')
  const lift = new Map<Block, number>()
  for (const source of new Set(primary.map(p => p.track))) {
    const spans = source.clips.filter(c => picked.has(c)).sort((a, b) => a.start - b.start)
    let cursor = 0, removed = 0, index = 0
    for (const b of blocks(source).sort((a, b) => a.start - b.start)) {
      if (picked.has(b)) continue
      while (index < spans.length && endOf(spans[index]) <= b.start) {
        const c = spans[index++]
        removed += Math.max(0, endOf(c) - Math.max(cursor, c.start))
        cursor = Math.max(cursor, endOf(c))
      }
      if (removed) lift.set(b, -removed)
    }
  }
  shift(seq, lift)
  for (const track of destinations) {
    if (track.generations?.some(b => b.start < at && at < endOf(b))) throw new Error('请在生成片段边界插入')
    const crossing = track.clips.filter(c => !picked.has(c) && c.start < at && at < endOf(c))
    if (crossing.length) partition(seq, isImage, members(seq, crossing), [at])
  }
  const push = destinations.flatMap(blocks).filter(b => b.start >= at && !picked.has(b))
  editGroup(seq, push, 'clips.move', duration)
  const added: { track: Track; clip: Clip }[] = []
  if (picks.length) editGroup(seq, primary.map(p => p.clip), 'clips.move', at - first, target)
  else {
    const ids = new Set(seq.tracks.flatMap(t => [t.id, ...blocks(t).map(b => b.id)]))
    const requested = args.id ?? args.clipId
    const id = requested === undefined ? uniqueId(ids, `clip-${at}`) : text(requested)
    if (requested !== undefined && ids.has(id)) throw new Error('片段 ID 已存在')
    const clip = { id, assetId: text(args.assetId), start: at, duration, offset: frame(args.offset ?? 0) }
    destinations[0].clips.push(clip)
    added.push({ track: destinations[0], clip })
  }
  for (const track of destinations) track.clips.sort((a, b) => a.start - b.start)
  return added
}

export function replace(seq: Sequence, args: Args) {
  const assetId = text(args.assetId)
  return selected(seq, args).map(({ track, clip }) => {
    editable(track)
    if (clip.link && owner(seq, clip.link)) throw new Error('请先解除生成片段的原声关联')
    const previousId = clip.assetId
    clip.assetId = assetId
    if (args.offset !== undefined) {
      const offset = frame(args.offset)
      Object.assign(clip, animationClock(clip, offset, 0), { offset })
    }
    return { track, clip, previousId }
  })
}

// Audio analysis reports source frames. Project each half-open interval through
// all speed segments, including reverse playback and repeated source visits.
export function removeSilence(seq: Sequence, args: Args, isImage: IsImage) {
  const { clip } = findClip(seq, args.clipId)
  const picks = members(seq, [clip])
  const track = picks.find(p => p.track.kind === 'video')?.track ?? picks[0].track
  const intervals = args.intervals ?? args.ranges
  if (!Array.isArray(intervals)) throw new Error('请指定静音区间 intervals')
  const padding = frame(args.padding ?? 0)
  const ranges: { start: number; end: number }[] = []
  const segments = retimePlan(clip).segments
  for (const interval of intervals) {
    const start = frame(interval.start), end = frame(interval.end)
    if (end <= start) throw new Error('静音结束帧须晚于开始帧')
    if (args.clock === 'timeline' || args.clock === 'local') {
      const origin = args.clock === 'timeline' ? clip.start : 0
      ranges.push({ start: start - origin, end: end - origin })
    } else for (const seg of segments) {
      const local = (at: number) => seg.at + Math.min(seg.duration, Math.max(0, Math.ceil((at - seg.from) / seg.speed - 1e-9)))
      const a = local(start), b = local(end)
      if (a !== b) ranges.push({ start: Math.min(a, b), end: Math.max(a, b) })
    }
  }
  const cuts: typeof ranges = []
  for (const r of ranges.sort((a, b) => a.start - b.start)) {
    const start = clip.start + Math.max(0, r.start), end = clip.start + Math.min(clip.duration, r.end)
    if (start >= end) continue
    const previous = cuts.at(-1)
    if (previous && previous.end >= start) previous.end = Math.max(previous.end, end)
    else cuts.push({ start, end })
  }
  const times: number[] = []
  for (const r of cuts) if (r.end - r.start > 2 * padding) times.push(r.start + padding, r.end - padding)
  if (!times.length) throw new Error('片段内没有可移除的静音')
  let removed = 0
  const positions = new Map<number, number>([[clip.start, clip.start]])
  for (let i = 0; i < times.length; i += 2) {
    positions.delete(times[i])
    if (args.ripple !== false) removed += times[i + 1] - times[i]
    positions.set(times[i + 1], times[i + 1] - removed)
  }
  partition(seq, isImage, picks, times, at => positions.get(at))
  if (removed) editGroup(seq, blocks(track).filter(b => b.start >= endOf(clip)), 'clips.move', -removed)
}
