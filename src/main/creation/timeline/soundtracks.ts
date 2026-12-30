import { randomUUID } from 'node:crypto'
import { isDeepStrictEqual } from 'node:util'
import type { Asset, Clip, Sequence, Track } from '../../../shared/creation'
import { ai, owner, sources } from '../lanes'
import { editable, members, resultClip } from '../trim'
import { checkRange, frame, item, type Args, type Assets } from './validation'

// One ordinary track per stream. An AI source owns its soundtrack until it is unlinked or converted.
export function pair(seq: Sequence, video: Track, asset: Asset, source: Clip) {
  if (asset.kind !== 'video') return
  if (!asset.audioStreams) { delete source.link; return }
  const { start, duration, offset, assetId } = source
  const streams = new Set<number>()
  const lane = owner(seq, video.id)!
  const legacy = ai(lane)
  if (source.link) for (const { track, clip } of members(seq, [source])) {
    if (track.kind !== 'audio' || clip.assetId !== assetId) continue
    streams.add(clip.stream ?? 0)
    if (legacy) track.linkedTrackId = video.id
  }
  const link = source.link ??= randomUUID()
  const index = seq.tracks.indexOf(lane) + 1
  for (let stream = 0; stream < asset.audioStreams; stream++) {
    if (streams.has(stream)) continue
    const clip: Clip = { id: randomUUID(), start, duration, offset, assetId, link, stream }
    if (source.speed !== undefined) clip.speed = source.speed
    if (source.speedKeys) clip.speedKeys = structuredClone(source.speedKeys)
    const audio: Track = { id: randomUUID(), name: `原声 ${stream + 1} · ${asset.name}`, kind: 'audio', start, duration, clips: [clip] }
    if (legacy) audio.linkedTrackId = video.id
    seq.tracks.splice(index + stream, 0, audio)
  }
}

export function removeSoundtrack(seq: Sequence, link: string, keep?: Asset) {
  seq.tracks = seq.tracks.filter(sound => {
    if (sound.kind !== 'audio') return true
    const retired = (c: Clip) => c.link === link && (!keep || c.assetId !== keep.id || (c.stream ?? 0) >= (keep.audioStreams ?? 0))
    if (!sound.clips.some(retired)) return true
    editable(sound)
    sound.clips = sound.clips.filter(c => !retired(c))
    if (sound.linkedTrackId === link) delete sound.linkedTrackId
    return sound.clips.length > 0 || !!sound.generations?.length
  })
}

// Align a full save with the picture, and flush AI timing before a later unlink/convert in the same batch.
export function syncSoundtracks(seq: Sequence, owners = sources(seq)) {
  const pictures = new Map<string, Pick<Clip, 'start' | 'duration' | 'offset' | 'speed' | 'speedKeys'>>()
  for (const track of owners) {
    if (track.kind === 'aiVideo' && track.selectedId) pictures.set(track.id, resultClip(track, track.selectedId))
    if (track.kind === 'video') for (const c of track.clips) if (c.link) pictures.set(c.link, c)
  }
  for (const sound of seq.tracks) {
    if (sound.kind !== 'audio') continue
    if (sound.linkedTrackId && !sound.clips.some(c => c.link === sound.linkedTrackId)) delete sound.linkedTrackId
    for (const clip of sound.clips) {
      const source = clip.link && pictures.get(clip.link)
      if (!source || (clip.start === source.start && clip.duration === source.duration && clip.offset === source.offset
        && clip.speed === source.speed && isDeepStrictEqual(clip.speedKeys, source.speedKeys))) continue
      editable(sound)
      clip.start = source.start
      clip.duration = source.duration
      clip.offset = source.offset
      clip.speed = source.speed
      clip.speedKeys = structuredClone(source.speedKeys)
    }
  }
}

export function choose(seq: Sequence, track: Track, asset: Asset, pairAudio = true) {
  if (!ai(track) || asset.kind !== (track.kind === 'aiVideo' ? 'video' : 'audio')) throw new Error('生成结果和片段类型不匹配')
  track.versions ??= []
  if (!track.versions.includes(asset.id)) track.versions.push(asset.id)
  track.selectedId = asset.id
  if (asset.kind === 'video' && pairAudio) {
    removeSoundtrack(seq, track.id, asset)
    pair(seq, track, asset, { ...resultClip(track, asset.id), link: track.id })
  }
}

export function convert(seq: Sequence, track: Track, asset: Asset, { id, targetTrackId, start = track.start }: Args) {
  if (asset.kind === 'text') throw new Error('文本素材不能用于时间线')
  // Keep the storyboard and its version history on the original track; hand its sound to the editable copy.
  const clip = { ...resultClip(track, asset.id), id: randomUUID(), name: track.name, start: frame(start) }
  if (track.scriptLink) clip.scriptLink = { ...track.scriptLink }
  if (targetTrackId === undefined) {
    const ordinary: Track = { id: id ?? randomUUID(), name: track.name, kind: asset.kind, start, duration: clip.duration, clips: [clip] }
    if (track.kind === 'aiAudio') ordinary.solo = track.solo
    seq.tracks.splice(seq.tracks.indexOf(owner(seq, track.id)!) + 1, 0, ordinary)
  } else {
    const target = item(seq.tracks, targetTrackId, '目标轨道')
    editable(target)
    if (target.kind !== asset.kind || target.linkedTrackId) throw new Error('请将生成结果放到同类型的轨道')
    target.clips.push(clip)
  }
  for (const sound of seq.tracks) {
    if (!sound.clips.some(c => c.link === track.id)) continue
    editable(sound)
    for (const c of sound.clips) if (c.link === track.id) {
      c.link = clip.link ??= randomUUID()
      c.start += start - track.start
    }
    if (sound.linkedTrackId === track.id) delete sound.linkedTrackId
  }
  if (track.kind === 'aiAudio') {
    delete track.solo
    track.muted = true
  } else track.hidden = true
}

// Only explicit source edits acquire streams. A cut of an unlinked picture stays silent.
export function applyClipSources(seq: Sequence, assets: Assets, changes: { track: Track; clip: Clip; previousId?: string }[]) {
  for (const { track, clip, previousId } of changes) {
    const asset = item(assets, clip.assetId, '素材')
    checkRange(seq, asset, clip)
    if (track.kind !== 'video' || previousId === clip.assetId) continue
    if (clip.link) removeSoundtrack(seq, clip.link, asset)
    pair(seq, track, asset, clip)
  }
}
