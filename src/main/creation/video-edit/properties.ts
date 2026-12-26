import type { AnimatedProperty, Clip, EffectKey, Sequence } from '../../../shared/creation'
import { secondsToFrames } from '../timeline'
import { editable } from '../trim'
import { findClip, frame, number, targets, text, type Args } from './shared'

const transform = ['x', 'y', 'scale', 'rotation'] as const
const mix = ['volume', 'pan', 'bass', 'treble', 'denoise', 'voiceEnhance'] as const
const fades = ['fadeIn', 'fadeOut'] as const
const picture = [...transform, 'opacity', 'effects', 'grade', 'mask', 'key', 'blend', 'transition'] as const
const animatedFields = [...transform, 'opacity', 'volume'] as const
const groups = { transform, mix, fades } as const
type Attribute = typeof picture[number] | typeof mix[number] | typeof fades[number]

export function attributes(seq: Sequence, args: Args) {
  const copy = args.action === 'clips.copyAttributes'
  const source = copy ? findClip(seq, args.sourceClipId) : undefined
  const values = args.values as Partial<Clip>
  const names = copy ? args.properties : Object.keys(values ?? {})
  if (!Array.isArray(names) || !names.length) throw new Error('请指定复制属性 properties 或设置值 values')
  const fields = new Set<Attribute>()
  for (const name of names) {
    if (copy && Object.hasOwn(groups, name)) {
      for (const field of groups[name as keyof typeof groups]) fields.add(field)
    } else if ([...picture, ...mix, ...fades].includes(name)) fields.add(name)
    else throw new Error(`未知片段属性：${name}`)
  }
  const input = source?.clip ?? values
  const origin = source ? animationHead(source.clip) : 0
  for (const { track, clip } of targets(seq, args)) {
    if (clip === source?.clip) continue
    editable(track)
    const allowed: readonly Attribute[] = track.kind === 'audio' ? [...mix, ...fades] : [...picture, ...fades]
    if (source && source.track.kind !== track.kind) throw new Error('请在同类片段间复制属性')
    const previous = animationHead(clip)
    const incoming: EffectKey[][] = []
    for (const field of fields) {
      if (!allowed.includes(field)) throw new Error(`轨道类型与属性不匹配：${field}`)
      const value = input[field]
      if (value == null) delete clip[field]
      else {
        if (field === 'fadeIn' || field === 'fadeOut') frame(value)
        else if ([...animatedFields, 'pan', 'bass', 'treble'].includes(field)) number(value)
        Object.assign(clip, { [field]: structuredClone(value) })
      }
      if (field === 'fadeIn') delete clip.fadeInElapsed
      if (field === 'fadeOut') delete clip.fadeOutTail
      if (field === 'transition' && clip.transition) delete clip.transition.elapsed
      if (field === 'effects') for (const effect of clip.effects ?? []) if (effect.keys) incoming.push(effect.keys)
    }
    for (const field of animatedFields) if (fields.has(field)) {
      const keys = source?.clip.animation?.[field]
      if (keys?.length) {
        const animation: NonNullable<Clip['animation']> = clip.animation ??= {}
        animation[field] = structuredClone(keys)
        incoming.push(animation[field])
      } else if (clip.animation) delete clip.animation[field]
    }
    // A trimmed source can start mid-curve. Keep the preceding keys (and their
    // easing) by moving the shared clock only when a copied key would go negative.
    let head = previous
    for (const keys of incoming) for (const key of keys) head = Math.max(head, origin - frame(key.at))
    if (head !== previous) {
      clip.animationShift = (clip.animationShift ?? 0) + head - previous
      for (const field of animatedFields) if (!fields.has(field)) {
        for (const key of clip.animation?.[field] ?? []) key.at += head - previous
      }
      if (!fields.has('effects')) for (const effect of clip.effects ?? []) {
        for (const key of effect.keys ?? []) key.at += head - previous
      }
    }
    for (const keys of incoming) for (const key of keys) key.at += head - origin
  }
}

const gainFactor = (db: unknown) => number(10 ** (number(db) / 20))

export function gain(seq: Sequence, args: Args) {
  const factor = gainFactor(args.db)
  for (const { track, clip } of targets(seq, args)) {
    editable(track)
    if (track.kind !== 'audio') throw new Error('请选择音频片段')
    clip.volume = number((clip.volume ?? 1) * factor)
    for (const key of clip.animation?.volume ?? []) key.value = number(key.value * factor)
  }
}

// The command uses visible clip-local frames; stored curves follow the trim clock.
const animationHead = (clip: Clip) => Math.round(clip.offset + (clip.animationShift ?? 0))

function keyAt(clip: Clip, at: unknown) {
  const local = frame(at)
  if (local >= clip.duration) throw new Error('请在片段内指定关键帧')
  return frame(animationHead(clip) + local)
}

function easing(args: Args, fallback: EffectKey['ease'] = 'linear'): Pick<EffectKey, 'ease' | 'curve'> {
  const ease = args.ease ?? (args.curve ? 'bezier' : fallback)
  if (ease === 'linear' || ease === 'smooth' || ease === 'hold') return { ease }
  if (ease !== 'bezier') throw new Error('请选择 linear、hold、smooth 或 bezier')
  const curve = args.curve ?? [0.42, 0, 0.58, 1]
  if (!Array.isArray(curve) || curve.length !== 4) throw new Error('贝塞尔曲线请填写 [x1,y1,x2,y2]')
  const [x1, y1, x2, y2] = curve.map(number)
  if (x1 < 0 || x1 > 1 || x2 < 0 || x2 > 1) throw new Error('贝塞尔曲线的横坐标范围为 0–1')
  return { ease, curve: [x1, y1, x2, y2] }
}

export function keyframes(seq: Sequence, args: Args, { track, clip } = findClip(seq, args.clipId)) {
  const target = args.action === 'keyframes.copy' && args.targetClipId !== undefined ? findClip(seq, args.targetClipId) : { track, clip }
  editable(target.track)
  const dest = target.clip
  let property = args.property as AnimatedProperty
  const changes: EffectKey[] = []
  let remove: number | undefined
  if (args.action === 'keyframes.preset') {
    const presets = {
      zoomIn: ['scale', 1, 1.15], zoomOut: ['scale', 1.15, 1],
      fadeIn: ['opacity', 0, 1], fadeOut: ['opacity', 1, 0],
      panLeft: ['x', seq.width / 10, -seq.width / 10], panRight: ['x', -seq.width / 10, seq.width / 10],
      volumeIn: ['volume', 0, 1], volumeOut: ['volume', 1, 0]
    } as const
    const name = text(args.preset) as keyof typeof presets
    if (!Object.hasOwn(presets, name)) throw new Error('未知动画预设')
    const [key, from, to] = presets[name]
    property = key
    const first = keyAt(clip, args.start ?? 0), last = keyAt(clip, args.end ?? clip.duration - 1)
    if (first >= last) throw new Error('动画预设需要至少两帧')
    changes.push({ at: first, value: number(args.fromValue ?? from), ...easing(args, 'smooth') },
      { at: last, value: number(args.toValue ?? to) })
  } else {
    if (!['x', 'y', 'rotation', 'opacity', 'scale', 'volume'].includes(property)) throw new Error('请指定动画属性 property')
    const at = keyAt(clip, args.at ?? args.from)
    if (args.action === 'keyframes.set') changes.push({ at, value: number(args.value), ...easing(args) })
    else {
      const point = clip.animation?.[property]?.find(k => k.at === at)
      if (!point) throw new Error('所选位置没有关键帧')
      if (args.action !== 'keyframes.copy') remove = at
      if (args.action !== 'keyframes.remove') {
        const style = args.ease === undefined && args.curve === undefined ? structuredClone(point) : easing(args)
        changes.push({ ...style, at: keyAt(dest, args.to), value: number(args.value ?? point.value) })
      }
    }
  }
  if ((target.track.kind === 'audio') !== (property === 'volume')) throw new Error('音频片段使用 volume，画面片段使用变换或不透明度')
  const animation: NonNullable<Clip['animation']> = dest.animation ??= {}
  const keys = (animation[property] ?? []).filter(k => k.at !== remove && (!changes.length || k.at < changes[0].at || k.at > changes[changes.length - 1].at))
  if (keys.length || changes.length) animation[property] = keys.concat(changes).sort((a, b) => a.at - b.at)
  else delete animation[property]
}

function voiceRanges(seq: Sequence, args: Args) {
  function range(from: unknown, to: unknown, source?: Pick<Clip, 'start' | 'duration'>) {
    const start = frame(from), end = frame(to)
    if (start >= end) throw new Error('闪避结束帧须晚于开始帧')
    return { start, end, source, maxEnd: end }
  }
  const ranges: ReturnType<typeof range>[] = []
  if (Array.isArray(args.ranges)) {
    for (const r of args.ranges) ranges.push(range(r.start, r.end))
  } else {
    const voice = seq.tracks.find(t => t.id === args.voiceTrackId && t.kind === 'audio')
    if (args.ranges != null || !voice) throw new Error('请指定人声音轨 voiceTrackId 或闪避区间 ranges')
    for (const c of [...voice.clips, ...(voice.generations ?? [])]) ranges.push(range(c.start, c.start + c.duration, c))
  }
  ranges.sort((a, b) => a.start - b.start)
  // Prefix maxima let each bed skip expired ranges even when voices overlap.
  for (let i = 1; i < ranges.length; i++) ranges[i].maxEnd = Math.max(ranges[i - 1].maxEnd, ranges[i].end)
  return ranges
}

function phrases(ranges: ReturnType<typeof voiceRanges>, clip: Clip, gap: number) {
  let lo = 0, hi = ranges.length
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2)
    if (ranges[mid].maxEnd <= clip.start) lo = mid + 1
    else hi = mid
  }
  // Merge only after excluding this bed and voices outside its visible span.
  const merged: { start: number; end: number }[] = []
  for (let i = lo; i < ranges.length; i++) {
    const { start, end, source } = ranges[i]
    if (start >= clip.start + clip.duration) break
    if (source === clip || end <= clip.start) continue
    const previous = merged.at(-1)
    if (previous && start - previous.end < gap) previous.end = Math.max(previous.end, end)
    else merged.push({ start, end })
  }
  if (!merged.length) throw new Error('闪避区间与音频片段没有重叠')
  return merged
}

export function duck(seq: Sequence, args: Args) {
  const beds = targets(seq, args)
  for (const { track } of beds) {
    editable(track)
    if (track.kind !== 'audio') throw new Error('请选择需要闪避的音频片段')
  }
  const ranges = voiceRanges(seq, args)
  const attack = frame(args.attack ?? secondsToFrames(seq, 0.1)), release = frame(args.release ?? secondsToFrames(seq, 0.3))
  const lead = Math.max(1, attack), tail = Math.max(1, release)
  const factor = gainFactor(args.db ?? -12)
  const releaseEase = release ? 'smooth' : 'hold'
  for (const { clip } of beds) {
    const base = number(args.volume ?? clip.volume ?? 1), low = number(base * factor)
    const keys: EffectKey[] = []
    const add = (local: number, value: number, ease: EffectKey['ease'] = 'smooth') => {
      keys.push({ at: keyAt(clip, local), value, ease })
    }
    for (const r of phrases(ranges, clip, lead + tail)) {
      const first = Math.max(0, r.start - clip.start), last = Math.min(clip.duration - 1, r.end - clip.start - 1)
      if (first > 0) add(Math.max(0, first - lead), base, attack ? 'smooth' : 'hold')
      if (first < last) add(first, low, 'hold')
      add(last, low, releaseEase)
      if (last < clip.duration - 1) add(Math.min(clip.duration - 1, last + tail), base)
    }
    clip.animation = { ...clip.animation, volume: keys }
  }
}
