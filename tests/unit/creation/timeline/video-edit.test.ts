import { describe, expect, it } from 'vitest'
import type { CreationProject, Sequence } from '../../../../src/shared/creation'
import { applyTimelineEdit } from '../../../../src/main/creation/timeline'
import { applyVideoEdit, editVideo } from '../../../../src/main/creation/video-edit'

function sequence(): Sequence {
  const timing = { assetId: 'film', start: 10, duration: 100, offset: 5, link: 'pair', speed: 2 }
  return {
    id: 's', name: '剪辑', updatedAt: 1, width: 1920, height: 1080, fps: 24, fpsDen: 1, sampleRate: 48000,
    tracks: [
      { id: 'v', kind: 'video', name: '画面', start: 10, duration: 100, clips: [
        { ...timing, id: 'picture', effects: [{ kind: 'contrast', value: 1.2 }], fadeIn: 30,
          animation: { x: [{ at: 5, value: 0 }, { at: 65, value: 100 }] } }
      ] },
      { id: 'a', kind: 'audio', name: '原声', start: 10, duration: 100, clips: [
        { ...timing, id: 'sound', stream: 0, volume: 0.8 }
      ] }
    ]
  }
}

function transaction() {
  const seq = sequence()
  for (const track of seq.tracks) delete track.clips[0].speed
  const project: CreationProject = {
    id: 'p', name: '剪辑', version: 1, updatedAt: 0, revision: 1, sequences: [seq], entities: [], types: [], jobs: [],
    assets: ['film', 'new'].map(id => ({ id, name: id, path: id, folder: '', updatedAt: 0, tags: [],
      kind: 'video', audioStreams: 1, duration: id === 'film' ? 10 : 5 }))
  }
  const assets = new Map(project.assets.map(a => [a.id, a]))
  const apply = (args: Record<string, unknown>) => applyVideoEdit(project, { sequenceId: seq.id, ...args }, assets)
  return { project, apply }
}

describe('video.edit transactions', () => {
  it('keeps detached pictures silent across cuts and pairs only newly inserted media', () => {
    const { project, apply } = transaction()
    applyTimelineEdit(project, 'timeline.edit', { sequenceId: 's', edits: [
      { op: 'clip.unlink', args: { trackId: 'v', id: 'picture' } }
    ] })
    apply({ action: 'markers.set', at: 30 })
    apply({ action: 'clips.splitAtMarkers', clipId: 'picture' })
    apply({ action: 'clips.removeSilence', clipId: 'picture', clock: 'local', intervals: [{ start: 2, end: 5 }] })
    apply({ action: 'clips.insert', trackId: 'v', at: 50, assetId: 'new', offset: 20, duration: 100 })
    const [video, added, detached] = project.sequences[0].tracks
    expect(video.clips.filter(c => c.assetId === 'film').map(c => c.link)).toEqual(Array(4).fill(undefined))
    expect(added.clips).toHaveLength(1)
    expect(added.clips[0].link).toBeTruthy()
    expect(added.clips[0].link).toBe(video.clips.find(c => c.assetId === 'new')?.link)
    expect(detached.clips).toHaveLength(1)
    expect(detached.clips[0].link).toBeUndefined()
  })

  it('checks normal-speed source ends on insert and replacement before publishing the sequence', () => {
    const { project, apply } = transaction()
    const original = project.sequences[0]
    const source = { assetId: 'new', offset: 21 }
    expect(() => apply({ ...source, action: 'clips.insert', trackId: 'v', at: 30, duration: 100 })).toThrow('超出素材时长')
    expect(() => apply({ ...source, action: 'clips.replace', clipId: 'sound' })).toThrow('超出素材时长')
    expect(project.sequences[0]).toBe(original)
    apply({ ...source, offset: 20, action: 'clips.replace', clipId: 'picture' })
    expect(project.sequences[0].tracks.map(t => t.clips[0].assetId)).toEqual(['new', 'new'])
    expect(project.sequences[0].tracks[1].clips[0].volume).toBe(0.8)
  })
})

describe('video edits before sequences.save', () => {
  it('updates a single marker without losing its note and rounds each beat from the origin', () => {
    const seq = sequence()
    seq.fps = 30000; seq.fpsDen = 1001
    const a = editVideo(seq, { action: 'markers.set', id: 'm', name: '开场', at: 80, color: '#ff0011', note: '旁白' })
    const b = editVideo(a, { action: 'markers.set', id: 'm', at: 1, color: null })
    expect(b.markers).toEqual([{ id: 'm', at: 1, name: '开场', note: '旁白' }])
    expect(a.markers?.[0].at).toBe(80)
    const c = editVideo(b, { action: 'markers.beats', start: 10, end: 100, bpm: 128 })
    expect(editVideo(c, { action: 'markers.remove', id: 'm' }).markers?.map(m => m.at)).toEqual([10, 24, 38, 52, 66, 80, 94])
    expect(seq.markers).toBeUndefined()
  })

  it('uses the visible clock for moves, copies and preset endpoints, including bezier handles', () => {
    const seq = sequence(), curve = [0.2, 0.1, 0.8, 1]
    const target = { clipId: 'picture', property: 'x' }
    const a = editVideo(seq, { ...target, action: 'keyframes.move', from: 0, to: 4, ease: 'bezier', curve })
    const b = editVideo(a, { ...target, action: 'keyframes.copy', from: 4, to: 60, value: 120 })
    expect(b.tracks[0].clips[0].animation?.x).toEqual([
      { at: 9, value: 0, ease: 'bezier', curve }, { at: 65, value: 120, ease: 'bezier', curve }
    ])
    const c = editVideo(b, { action: 'keyframes.preset', clipId: 'picture', preset: 'zoomIn' })
    expect(c.tracks[0].clips[0].animation?.scale).toEqual([{ at: 5, value: 1, ease: 'smooth' }, { at: 104, value: 1.15 }])
    expect(seq.tracks[0].clips[0].animation?.x?.[0].at).toBe(5)
  })

  it('preserves effects, audio and source clocks through replacement, marker cuts and save', () => {
    const seq = sequence()
    seq.markers = [10, 30, 30, 60, 110].map((at, i) => ({ id: `m${i}`, name: '切', at }))
    const replaced = editVideo(seq, { action: 'clips.replace', clipId: 'picture', assetId: 'new', offset: 8 })
    const split = editVideo(replaced, { action: 'clips.splitAtMarkers', clipIds: ['picture', 'sound'] })
    const project: CreationProject = {
      id: 'p', name: '测试', version: 1, updatedAt: 0, revision: 1, sequences: [seq], entities: [], types: [], jobs: [],
      assets: [{ id: 'new', name: '新片', path: 'new', folder: '', updatedAt: 0, tags: [], kind: 'video', audioStreams: 1, duration: 10 }]
    }
    applyTimelineEdit(project, 'sequences.save', { sequence: split })
    const [video, audio] = project.sequences[0].tracks
    expect(video.clips.map(c => [c.start, c.duration, c.offset])).toEqual([[10, 20, 8], [30, 30, 48], [60, 50, 108]])
    expect(video.clips[1]).toMatchObject({ animationShift: -23, fadeInElapsed: 20, effects: seq.tracks[0].clips[0].effects })
    expect(audio.clips.map(c => c.link)).toEqual(video.clips.map(c => c.link))
    expect(new Set(video.clips.map(c => c.link)).size).toBe(3)
    expect(audio.clips.map(c => [c.assetId, c.volume])).toEqual(Array(3).fill(['new', 0.8]))
    expect(seq.tracks[0].clips[0].assetId).toBe('film')
    seq.tracks[1].locked = true
    expect(() => editVideo(seq, { action: 'clips.splitAtMarkers', clipId: 'picture' })).toThrow('解锁')
  })

  it('groups independently of sound links and moves a whole group by one member', () => {
    const seq = sequence()
    seq.tracks[0].clips.push({ id: 'title', assetId: 'title', start: 120, duration: 10, offset: 0 })
    const grouped = editVideo(seq, { action: 'clips.group', clipIds: ['picture', 'title'], groupId: 'scene' })
    expect(grouped.tracks.flatMap(t => t.clips.map(c => c.groupId))).toEqual(['scene', 'scene', 'scene'])
    const moved = editVideo(grouped, { action: 'clips.insert', clipId: 'sound', at: 20 })
    expect(moved.tracks.flatMap(t => t.clips.map(c => c.start))).toEqual([20, 130, 20])
    const ungrouped = editVideo(moved, { action: 'clips.ungroup', groupId: 'scene' })
    expect(ungrouped.tracks.flatMap(t => t.clips.map(c => c.groupId))).toEqual([undefined, undefined, undefined])
    expect(ungrouped.tracks[1].clips[0].link).toBe('pair')
    grouped.tracks[1].locked = true
    expect(() => editVideo(grouped, { action: 'clips.ungroup', clipId: 'title' })).toThrow('解锁')
  })

  it('splits a linked cut to insert, then lifts it before reinserting and closes gaps once', () => {
    const seq = sequence()
    const args = { action: 'clips.insert', trackId: 'v', assetId: 'title', at: 30, duration: 7, id: 'title' }
    const inserted = editVideo(seq, args)
    const spans = (s: Sequence) => s.tracks.map(t => t.clips.map(c => [c.start, c.duration, c.offset]))
    expect(spans(inserted)).toEqual([[[10, 20, 5], [30, 7, 0], [37, 80, 45]], [[10, 20, 5], [37, 80, 45]]])
    const moved = editVideo(inserted, { action: 'clips.insert', clipId: 'title', at: 10 })
    expect(spans(moved)).toEqual([[[10, 7, 0], [17, 20, 5], [37, 80, 45]], [[17, 20, 5], [37, 80, 45]]])
    const closed = editVideo(moved, { action: 'clips.closeGaps', trackId: 'v' })
    expect(spans(closed)).toEqual([[[0, 7, 0], [7, 20, 5], [27, 80, 45]], [[7, 20, 5], [27, 80, 45]]])
    seq.tracks[1].locked = true
    expect(() => editVideo(seq, args)).toThrow('解锁')
    expect(() => editVideo(seq, { action: 'clips.closeGaps', trackId: 'v' })).toThrow('解锁')
  })

  it('maps analyzed source silence through speed, merges ranges and ripples the next cut', () => {
    const seq = sequence()
    seq.tracks[0].clips.push({ id: 'next', assetId: 'film', start: 115, duration: 5, offset: 0 })
    const args = { action: 'clips.removeSilence', clipId: 'sound', intervals: [{ start: 35, end: 65 }, { start: 25, end: 45 }] }
    const [v, a] = editVideo(seq, args).tracks
    expect(v.clips.map(c => [c.start, c.duration, c.offset])).toEqual([[10, 10, 5], [20, 70, 65], [95, 5, 0]])
    expect(a.clips.map(c => c.link)).toEqual(v.clips.slice(0, 2).map(c => c.link))
    expect(a.clips[1].link).not.toBe('pair')
    expect(v.clips[1].animationShift).toBe(-30)
    for (const track of seq.tracks) track.clips[0].speed = -2
    const reverse = editVideo(seq, { ...args, ripple: false, padding: 1 })
    expect(reverse.tracks[1].clips.map(c => [c.start, c.duration, c.offset])).toEqual([[10, 71, 63], [99, 11, 5]])
    seq.tracks[0].locked = true
    expect(() => editVideo(seq, args)).toThrow('解锁')
  })

  it('copies selected picture attributes, preserving both trimmed curves and unrelated target automation', () => {
    const seq = sequence(), [v, a] = seq.tracks
    const source = v.clips[0]
    source.grade = { hue: 20 }
    source.effects![0].keys = [{ at: 2, value: 1, ease: 'smooth' }, { at: 10, value: 2 }]
    for (const start of [120, 180]) v.clips.push({ id: `v${start}`, assetId: 'film', start, duration: 40, offset: 0,
      animation: { opacity: [{ at: 1, value: 0.5 }] }, fadeOut: 4 })
    a.locked = true
    const args = { action: 'clips.copyAttributes', sourceClipId: 'picture', clipIds: ['v120', 'v180'], properties: ['effects', 'grade', 'x'] }
    const result = editVideo(seq, args)
    const [, first, second] = result.tracks[0].clips
    expect(first).toMatchObject({ assetId: 'film', start: 120, duration: 40, offset: 0, fadeOut: 4, grade: { hue: 20 },
      animationShift: 3, animation: { x: [{ at: 3, value: 0 }, { at: 63, value: 100 }], opacity: [{ at: 4, value: 0.5 }] } })
    expect(first.effects?.[0].keys).toEqual([{ at: 0, value: 1, ease: 'smooth' }, { at: 8, value: 2 }])
    expect(second.effects).toEqual(first.effects)
    expect(second.effects).not.toBe(first.effects)
    expect(first.fadeIn).toBeUndefined()
    expect(result.tracks[1]).toEqual(a)
    expect(v.clips[1].grade).toBeUndefined()
    expect(() => editVideo(seq, { ...args, properties: ['assetId'] })).toThrow('未知片段属性')
  })

  it('sets and clears attributes on exact streams, copies a mix and adjusts keyed gain once', () => {
    const seq = sequence(), [v, a] = seq.tracks
    a.clips.push({ id: 'music', assetId: 'song', start: 120, duration: 30, offset: 2, denoise: true })
    v.locked = true
    const adjusted = editVideo(seq, { action: 'clips.setAttributes', clipIds: ['sound', 'music'], values: { pan: -0.2, voiceEnhance: true, denoise: null } })
    const keyed = editVideo(adjusted, { action: 'keyframes.preset', clipIds: ['sound', 'music'], preset: 'volumeIn' })
    expect(keyed.tracks[1].clips[1].animation?.volume?.at(-1)?.at).toBe(31)
    const copied = editVideo(keyed, { action: 'clips.copyAttributes', sourceClipId: 'sound', clipIds: ['music'], properties: ['mix'] })
    const result = editVideo(copied, { action: 'audio.gain', clipIds: ['sound', 'music', 'music'], db: -20 })
    const music = result.tracks[1].clips[1]
    expect(music).toMatchObject({ pan: -0.2, voiceEnhance: true, start: 120, assetId: 'song' })
    expect(music.denoise).toBeUndefined()
    expect(music.volume).toBeCloseTo(0.08)
    expect(music.animation?.volume?.at(-1)).toEqual({ at: 101, value: 0.1 })
    const reset = editVideo(result, { action: 'clips.setAttributes', clipId: 'music', values: { volume: 0 } })
    expect(reset.tracks[1].clips[1].animation?.volume).toBeUndefined()
    expect(reset.tracks[1].clips[1].volume).toBe(0)
    expect(() => editVideo(seq, { action: 'clips.setAttributes', clipId: 'picture', values: { opacity: 0 } })).toThrow('解锁')
    expect(() => editVideo(seq, { action: 'clips.setAttributes', clipId: 'sound', values: { opacity: 0 } })).toThrow('轨道类型')
  })

  it('excludes each bed only from its own envelope and includes generated voice clips', () => {
    const seq = sequence(), audio = seq.tracks[1]
    const args = { action: 'audio.duck', voiceTrackId: 'a', attack: 0, release: 0, db: -20 }
    expect(() => editVideo(seq, { ...args, clipId: 'sound' })).toThrow('没有重叠')
    audio.clips.push({ id: 'music', assetId: 'song', start: 30, duration: 10, offset: 2, volume: 0.5 })
    audio.generations = [{ id: 'voice', kind: 'aiAudio', name: '旁白', start: 42, duration: 1, clips: [] }]
    const [sound, music] = editVideo(seq, { ...args, clipIds: ['music', 'sound'] }).tracks[1].clips
    expect(sound.animation?.volume?.map(k => k.at)).toEqual([24, 25, 34, 35, 36, 37, 38])
    expect(music.animation?.volume).toEqual([{ at: 2, value: 0.05, ease: 'hold' }, { at: 11, value: 0.05, ease: 'hold' }])
  })

  it('merges per bed only below the attack plus release gap, preserving nested and touching ranges', () => {
    const seq = sequence()
    seq.tracks[1].clips.push({ id: 'music', assetId: 'song', start: 60, duration: 25, offset: 0 })
    const ranges = [{ start: 75, end: 80 }, { start: 30, end: 35 }, { start: 20, end: 65 },
      { start: 50, end: 60 }, { start: 69, end: 70 }, { start: 85, end: 90 }]
    const args = { action: 'audio.duck', attack: 2, release: 3, ranges }
    const [sound, music] = editVideo(seq, { ...args, clipIds: ['sound', 'music'] }).tracks[1].clips
    expect(sound.animation?.volume?.map(k => k.at)).toEqual([13, 15, 64, 67, 68, 70, 74, 77, 78, 80, 84, 87])
    expect(music.animation?.volume?.map(k => k.at)).toEqual([0, 9, 12, 13, 15, 19, 22])
    expect(ranges[2].end).toBe(65)
    expect(() => editVideo(seq, { ...args, clipId: 'music', ranges: [ranges[3], ranges[5]] })).toThrow('没有重叠')
  })

  it('merges overlapping voice ranges and returns to the original gain', () => {
    const seq = editVideo(sequence(), { action: 'audio.duck', clipId: 'sound', attack: 3, release: 6, db: -20,
      ranges: [{ start: 35, end: 45 }, { start: 30, end: 40 }] })
    const keys = seq.tracks[1].clips[0].animation!.volume!
    expect(keys.map(k => k.at)).toEqual([22, 25, 39, 45])
    expect(keys[1].value).toBeCloseTo(0.08)
    expect(keys.at(-1)?.value).toBe(0.8)
  })
})
