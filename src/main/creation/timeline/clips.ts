import { randomUUID } from 'node:crypto'
import type { Clip, Sequence, Track } from '../../../shared/creation'
import { entrance } from '../effects'
import { sliceFades } from '../fades'
import { ai, laneKind, owner } from '../lanes'
import { animationClock, retimeDuration, retimeRange } from '../retime'
import { editable, editGroup, members, trim } from '../trim'
import { pair } from './soundtracks'
import { checkRange, frame, item, mediaFrames, type Args, type Assets } from './validation'

export function selectedClips(seq: Sequence, ids?: string[]) {
  if (!Array.isArray(ids) || !ids.length) throw new Error('请选择片段')
  const wanted = new Set(ids)
  const selected = new Map<string, Clip | Track>()
  for (const track of seq.tracks) for (const clip of [...track.clips, ...track.generations ?? []]) {
    if (!wanted.has(clip.id)) continue
    if (selected.has(clip.id)) throw new Error(`片段 ID 重复：${clip.id}`)
    selected.set(clip.id, clip)
  }
  return Array.from(wanted, id => item(selected, id, '片段'))
}

export function editClip(seq: Sequence, track: Track, op: string, args: Args, assets: Assets) {
  if (ai(track)) throw new Error('请先将生成结果转为素材片段')
  if (track.linkedTrackId && op !== 'clip.unlink') throw new Error('请先解绑 AI 原声，或编辑对应的视频生成片段')
  if (op === 'clip.add') {
    const asset = item(assets, args.assetId, '素材')
    if (asset.kind === 'text' || laneKind(asset.kind) !== laneKind(track.kind)) throw new Error('素材和轨道类型不匹配')
    const offset = args.offset ?? 0
    const duration = args.duration ?? retimeDuration(mediaFrames(seq, asset) - offset, args)
    const clip: Clip = { id: args.id ?? randomUUID(), assetId: asset.id, start: args.start ?? track.start, duration, offset }
    if (typeof args.name === 'string') clip.name = args.name
    if (args.speed !== undefined) clip.speed = args.speed
    if (args.speedKeys) clip.speedKeys = args.speedKeys
    checkRange(seq, asset, clip)
    track.clips.push(clip)
    pair(seq, track, asset, clip)
    return
  }
  const source = item(track.clips, args.clipId ?? args.id, '片段')
  const generated = source.link && owner(seq, source.link)
  if (generated && generated.generations?.some(g => g.id === source.link)) {
    editable(generated)
    if (!['clip.move', 'clip.unlink', 'clip.remove'].includes(op)) throw new Error('请编辑对应的视频生成片段，或先解除原声关联')
  }
  if (op === 'clip.move') return editGroup(seq, [source], 'clips.move', frame(args.start) - source.start)
  if (op === 'clip.remove') return editGroup(seq, [source], 'clips.remove')
  if (op !== 'clip.split' && op !== 'clip.unlink') {
    if (op === 'clip.trim' && args.start !== undefined) frame(args.start)
    return trim(seq, { track, clip: source }, op, args, c => checkRange(seq, item(assets, c.assetId, '素材'), c),
      c => assets.get(c.assetId)?.kind === 'image')
  }
  const rightLink = op === 'clip.split' && source.link ? randomUUID() : undefined
  for (const { track: t, clip } of members(seq, [source])) {
    editable(t)
    if (t.linkedTrackId) {
      if (op !== 'clip.unlink') throw new Error('请先解绑 AI 原声，或编辑对应的视频生成片段')
      editable(item(seq.tracks, t.linkedTrackId, '视频生成片段'))
    }
    if (op === 'clip.unlink') {
      delete clip.link
      delete t.linkedTrackId
      continue
    }
    const length = frame(args.at) - clip.start
    if (length <= 0 || length >= clip.duration) throw new Error('请在片段内部切分')
    const right = retimeRange(clip, length, clip.duration - length)
    if (assets.get(clip.assetId)?.kind === 'image') right.offset = 0
    const left = retimeRange(clip, 0, length)
    const continued = { ...clip, ...right, ...animationClock(clip, right.offset, length),
      ...sliceFades(clip, length, clip.duration), id: randomUUID(), link: rightLink }
    if (clip.transition) {
      continued.transition = entrance(clip, undefined, length)
      clip.transition = entrance(clip)
    }
    t.clips.push(continued)
    Object.assign(clip, animationClock(clip, left.offset, 0), sliceFades(clip, 0, length), left)
  }
}
