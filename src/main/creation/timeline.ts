import { randomUUID } from 'node:crypto'
import type { AudioCue, CreationCommand, CreationProject, Keyframe, Sequence, Shot, Track } from '../../shared/creation'
import { ai, owner, sources } from './lanes'
import { editable, editGroup, members } from './trim'
import { editClip, selectedClips } from './timeline/clips'
import { durationSteps, mark, resize } from './timeline/generation'
import { choose, convert, pair, removeSoundtrack, syncSoundtracks } from './timeline/soundtracks'
import { checkTrackLocks, frame, item, names, normalize, secondsToFrames, snapDuration, validateSequence,
  type Args, type Assets } from './timeline/validation'

export { modelDurations, previewFrame, shotPlan, trackMarks } from './timeline/generation'
export { applyClipSources } from './timeline/soundtracks'
export { checkTrackLocks, framesToSeconds, secondsToFrames, snapDuration } from './timeline/validation'

// timeline.edit { sequenceId, edits: [{ op, args }] }. Times are sequence frames.
// generation.add { trackId, id?, start?, duration?, ...settings }; its ID owns local shots, frames, cues and versions.
// clips.move / clips.copy { ids, delta?, trackId? }; clips.remove { ids }. Only an explicit target changes lanes.
// track.add { id?, kind, index?, start?, duration?, snap?, ...track settings }; all remaining edits take trackId.
// track.set { name?, locked?, hidden?, muted?, solo?, director?, provider?, model?, modelSpec?, mode?, ratio?, resolution?, seed?, generateAudio?, options?, preview? }
// track.move { start }; track.resize { duration, head?, scale?, snap? }; track.remove {}
// clip.add { id?, assetId, start?, duration?, offset?, speed?, speedKeys? }; clip.move { id, start }
// clip.trim { id, start?, duration?, offset?, speed?, speedKeys? }; omit offset to follow the source at the cut.
// clip.split { id, at }; clip.unlink / clip.remove { id }
// clip.ripple / clip.roll / clip.slip / clip.slide { clipId, delta }; signed sequence frames, ripple and roll at the right cut.
// shot.set / frame.set / cue.set take inline Shot / Keyframe / AudioCue fields (id optional); *.remove { id }
// version.select { assetId }; version.convert { assetId?, id?, targetTrackId?, start? }

const switches = ['locked', 'hidden', 'muted', 'solo'] as const

function settings(track: Track, args: Args, lane = track) {
  const switching = args.provider && args.provider !== (track.provider ?? 'jimeng-novel')
  if (switching || track.kind === 'aiVideo' && 'model' in args && args.model !== track.model) {
    if (switching) delete track.model
    for (const key of ['modelSpec', 'ratio', 'resolution', 'seed', 'generateAudio', 'options'] as const) delete track[key]
  }
  for (const key of switches) if (key in args) lane[key] = args[key]
  for (const key of ['name', 'director', 'provider', 'model', 'modelSpec', 'mode',
    'ratio', 'resolution', 'seed', 'generateAudio', 'options', 'preview'] as const) {
    if (key in args) Object.assign(track, { [key]: args[key] })
  }
}

function edit(seq: Sequence, { op, args }: CreationCommand, assets: Assets) {
  const { trackId, ...a } = args as Args
  if (op === 'clips.move' || op === 'clips.copy' || op === 'clips.remove') {
    const target = trackId === undefined || op === 'clips.remove' ? undefined : item(seq.tracks, trackId, '轨道')
    if (target && ai(target)) throw new Error('请选择视频或音频轨道')
    return editGroup(seq, selectedClips(seq, a.ids), op, a.delta, target)
  }
  if (op === 'generation.add' || op === 'track.add') {
    const lane = op === 'generation.add' ? item(seq.tracks, trackId, '轨道') : undefined
    if (lane) editable(lane)
    const kind = lane ? (lane.kind === 'audio' ? 'aiAudio' : 'aiVideo') : a.kind
    if (!kind || !Object.hasOwn(names, kind)) throw new Error('请选择轨道类型')
    const track: Track = { id: a.id ?? randomUUID(), kind, name: names[kind], start: frame(a.start ?? 0), duration: 0, clips: [] }
    settings(track, a, lane)
    if (ai(track)) track.duration = snapDuration(seq, a.duration ?? secondsToFrames(seq, 15), durationSteps(track, a.snap))
    normalize(track)
    if (lane) (lane.generations ??= []).push(track)
    else seq.tracks.splice(a.index ?? seq.tracks.length, 0, track)
    return
  }
  const lane = owner(seq, trackId)
  const track = lane?.id === trackId ? lane : lane?.generations?.find(g => g.id === trackId)
  if (!lane || !track) throw new Error(`找不到轨道或生成片段：${trackId}`)
  if (op === 'track.set') {
    if (lane.locked && a.locked !== false && Object.keys(a).some(key => !switches.some(flag => flag === key))) editable(lane)
    return settings(track, a, lane)
  }
  editable(lane)
  if (op.startsWith('clip.')) return editClip(seq, track, op, a, assets)
  switch (op) {
    case 'track.move': {
      normalize(track)
      const start = frame(a.start)
      const delta = start - track.start
      if (track.linkedTrackId) throw new Error('请先解绑 AI 原声，或移动对应的视频生成片段')
      editGroup(seq, [...track.clips, ...track.generations ?? []], 'clips.move', delta)
      track.start = start
      if (track.kind === 'aiVideo') syncSoundtracks(seq, [track])
      break
    }
    case 'track.resize':
      resize(seq, track, a)
      if (track.kind === 'aiVideo') syncSoundtracks(seq, [track])
      break
    case 'track.remove': {
      if (track.kind === 'aiVideo') removeSoundtrack(seq, track.id)
      if (track !== lane) {
        lane.generations = lane.generations!.filter(g => g !== track)
        break
      }
      for (const g of track.generations ?? []) if (g.kind === 'aiVideo') removeSoundtrack(seq, g.id)
      if (track.linkedTrackId) editable(item(seq.tracks, track.linkedTrackId, '视频生成片段'))
      seq.tracks.splice(seq.tracks.indexOf(track), 1)
      const rest = members(seq, track.clips)
      const sounds = new Set(rest.filter(m => m.track.kind === 'audio').map(m => m.clip.link))
      for (const member of rest) {
        if (track.kind === 'audio' && sounds.has(member.clip.link)) continue
        editable(member.track)
        delete member.clip.link
      }
      break
    }
    case 'shot.set': case 'shot.remove':
      if (track.kind !== 'aiVideo') throw new Error('请选择视频生成片段')
      mark<Shot>(track.shots ??= [], op, a, { start: 0, prompt: '' }, 'start')
      break
    case 'frame.set': case 'frame.remove':
      if (track.kind !== 'aiVideo') throw new Error('请选择视频生成片段')
      mark<Keyframe>(track.frames ??= [], op, a, { at: 0, prompt: '', assetId: '', submit: true }, 'at')
      break
    case 'cue.set': case 'cue.remove':
      if (track.kind !== 'aiAudio') throw new Error('请选择音频生成片段')
      mark<AudioCue>(track.cues ??= [], op, a, { at: 0, text: '' }, 'at')
      break
    case 'version.select': case 'version.convert': {
      const asset = item(assets, a.assetId ?? track.selectedId, '生成结果')
      // Dropping the current take only transfers still-paired streams. Explicit selection can recreate them.
      const drop = op === 'version.convert' && (a.targetTrackId !== undefined || a.start !== undefined)
      choose(seq, track, asset, !drop || asset.id !== track.selectedId)
      track.preview = false
      if (track !== lane) { delete track.hidden; delete track.muted }
      if (op === 'version.convert') convert(seq, track, asset, a)
      break
    }
    default: throw new Error(`未知时间线操作：${op}`)
  }
}

export function alignClips(seq: Sequence) {
  syncSoundtracks(seq)
  for (const lane of seq.tracks) normalize(lane)
}

function save(seq: Sequence, old: Sequence | undefined, assets: Assets) {
  seq.id ||= randomUUID()
  seq.name ||= '视频'
  seq.fps = frame(seq.fps ?? 30, 1)
  seq.fpsDen = frame(seq.fpsDen ?? 1, 1)
  seq.width = frame(seq.width ?? 1920, 1)
  seq.height = frame(seq.height ?? 1080, 1)
  seq.sampleRate = frame(seq.sampleRate ?? 48000, 1)
  // An explicit [] is a deliberately empty edit, including after the last lane is deleted.
  if (!seq.tracks) {
    seq.tracks = []
    if (!old) for (const kind of ['video', 'audio']) edit(seq, { op: 'track.add', args: { kind } }, assets)
  }
  // GPUI may supply the streams itself. Only complete new sources, never re-link an independent edit on save.
  for (const track of seq.tracks) normalize(track)
  const all = sources(seq)
  const selected = new Set(all.filter(t => t.selectedId).map(t => t.id))
  const previous = new Map<string, Track>()
  for (const track of old ? sources(old) : []) {
    if (!previous.has(track.id)) previous.set(track.id, track)
    if (track.kind === 'aiVideo' && track.selectedId && !selected.has(track.id)) {
      removeSoundtrack(seq, track.id)
    }
  }
  // A lane change keeps the clip identity, including any intentionally detached streams.
  const originals = new Map(old?.tracks.flatMap(t => t.clips.map(c => [`${t.kind}:${c.id}`, c] as const)))
  for (const track of all) {
    if (ai(track) && track.selectedId) {
      choose(seq, track, item(assets, track.selectedId, '生成结果'), previous.get(track.id)?.selectedId !== track.selectedId)
    }
    for (const clip of track.clips) {
      const before = originals.get(`${track.kind}:${clip.id}`)
      // Editing one fade re-anchors just that edge to the visible clip.
      if (before && before.fadeIn !== clip.fadeIn) delete clip.fadeInElapsed
      if (before && before.fadeOut !== clip.fadeOut) delete clip.fadeOutTail
      if (before?.transition && clip.transition && (before.transition.duration !== clip.transition.duration ||
        before.transition.kind !== clip.transition.kind)) delete clip.transition.elapsed
      if (track.kind !== 'video' || before?.assetId === clip.assetId) continue
      const asset = item(assets, clip.assetId, '素材')
      if (before?.link) removeSoundtrack(seq, before.link, asset)
      pair(seq, track, asset, clip)
    }
  }
}

/** The project owner commits the complete batch as one revision. No intermediate sequence escapes on failure. */
export function applyTimelineEdit(project: CreationProject, op: string, args: Record<string, unknown>,
  assets: Assets = new Map(project.assets.map(a => [a.id, a]))): void {
  let sequence: Sequence
  if (op === 'sequences.save') {
    sequence = structuredClone(args.sequence as Sequence)
    save(sequence, project.sequences.find(s => s.id === sequence.id), assets)
  } else if (op === 'timeline.edit') {
    sequence = structuredClone(item(project.sequences, args.sequenceId, '视频'))
    for (const command of structuredClone(args.edits as CreationCommand[])) edit(sequence, command, assets)
  } else throw new Error(`未知视频操作：${op}`)
  commitSequence(project, sequence, assets, op === 'sequences.save')
}

export function commitSequence(project: CreationProject, sequence: Sequence, assets: Assets, checkLocks = true) {
  alignClips(sequence)
  validateSequence(sequence, assets)
  sequence.updatedAt = Date.now()
  const index = project.sequences.findIndex(s => s.id === sequence.id)
  if (index < 0) project.sequences.push(sequence)
  else {
    if (checkLocks) checkTrackLocks(project.sequences[index], sequence)
    project.sequences[index] = sequence
  }
}

export function selectVersion(project: CreationProject, sequenceId: string, trackId: string, assetId: string): void {
  applyTimelineEdit(project, 'timeline.edit', { sequenceId, edits: [{ op: 'version.select', args: { trackId, assetId } }] })
}
