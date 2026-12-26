import type { Clip, EffectKey, Sequence } from '../../shared/creation'
import type { Motion, Region } from './analysis'
import { bezier } from './effects/bezier'
import { lanes } from './lanes'
import { editable } from './trim'

// Evaluate the existing curve in stored key time, advancing once through the selection.
function sampler(keys: EffectKey[], base: number) {
  let next = 0
  return (at: number) => {
    while (next < keys.length && keys[next].at <= at) next++
    const a = keys[next - 1], b = keys[next]
    if (!a) return b?.value ?? base
    if (!b || a.ease === 'hold') return a.value
    const t = (at - a.at) / (b.at - a.at)
    const weight = a.ease === 'bezier' ? Number(bezier(t, a.curve)) : a.ease === 'smooth' ? t * t * (3 - 2 * t) : t
    return a.value + (b.value - a.value) * weight
  }
}

function smoothed(points: Motion[], axis: 'x' | 'y', radius: number) {
  let sum = 0, left = 0, right = 0
  return points.map((_, i) => {
    while (right < points.length && right <= i + radius) sum += points[right++][axis]
    while (left < i - radius) sum -= points[left++][axis]
    return sum / (right - left)
  })
}

function applyAxis(clip: Clip, axis: 'x' | 'y', points: Motion[], radius: number, strength: number, target?: number) {
  const animation: NonNullable<Clip['animation']> = clip.animation ??= {}
  const keys = (animation[axis] ?? []).sort((a, b) => a.at - b.at)
  const original = sampler(keys, clip[axis] ?? 0)
  const origin = Math.round(clip.offset + (clip.animationShift ?? 0))
  const first = origin + points[0].frame - clip.start, last = first + points.length - 1
  const updated = keys.filter(k => k.at < first)
  // Keep the correction local even on a previously unkeyed clip (end keys otherwise hold).
  if (first > origin && updated.at(-1)?.at !== first - 1) updated.push({ at: first - 1, value: original(first - 1) })
  const filtered = smoothed(points, axis, radius)
  for (let i = 0; i < points.length; i++) {
    const smooth = filtered[i]
    // Stabilize removes only jitter; reframing follows the smoothed subject centre.
    const correction = target === undefined ? smooth - points[i][axis] : target - smooth
    updated.push({ at: first + i, value: original(first + i) + strength * correction, ease: 'linear' })
  }
  if (last + 1 < origin + clip.duration && !keys.some(k => k.at === last + 1)) {
    updated.push({ at: last + 1, value: original(last + 1) })
  }
  animation[axis] = updated.concat(keys.filter(k => k.at > last))
}

/** Pass motion and region directly from frames.analyze. Targets are sequence pixels. */
export function motionEdit(seq: Sequence, args: Record<string, unknown>): Sequence {
  const result = structuredClone(lanes(seq))
  applyMotion(result, args)
  return result
}

export function applyMotion(seq: Sequence, args: Record<string, unknown>): void {
  const mask = args.action === 'motion.mask'
  if (!mask && args.action !== 'motion.stabilize' && args.action !== 'motion.reframe') throw new Error('请选择防抖、重新构图或蒙版跟踪')
  const track = seq.tracks.find(t => t.clips.some(c => c.id === args.clipId))
  if (track?.kind !== 'video') throw new Error('请选择画面素材片段')
  editable(track)
  const clip = track.clips.find(c => c.id === args.clipId)!
  const motion = args.motion as Motion[]
  if (!Array.isArray(motion) || motion.some((p, i) => !Number.isSafeInteger(p?.frame) || p.frame < 0
    || p.frame !== motion[0].frame + i || !Number.isFinite(p.x) || !Number.isFinite(p.y))) {
    throw new Error('请提供逐帧连续的跟踪位移 motion')
  }
  const points = motion.filter(p => p.frame >= clip.start && p.frame < clip.start + clip.duration)
  if (points.length < 2) throw new Error('跟踪范围在片段内须至少覆盖两帧')
  const radius = args.radius ?? (mask ? 0 : 5), strength = args.strength ?? 1
  if (typeof radius !== 'number' || !Number.isSafeInteger(radius) || radius < 0) throw new Error('平滑半径须为非负整数帧')
  if (typeof strength !== 'number' || !(strength >= 0 && strength <= 1)) throw new Error('调整强度范围为 0–1')
  let x: number | undefined, y: number | undefined
  if (mask || args.action === 'motion.reframe') {
    const box = args.region as Region
    const targetX = args.targetX ?? seq.width / 2, targetY = args.targetY ?? seq.height / 2
    if (!box || ![box.x, box.y, box.width, box.height].every(Number.isFinite) || box.width <= 0 || box.height <= 0) {
      throw new Error('请提供跟踪起始区域 region')
    }
    if (mask) {
      const shape = args.shape ?? clip.mask?.shape ?? 'ellipse'
      if (shape !== 'ellipse' && shape !== 'box') throw new Error('跟踪请选用椭圆或矩形蒙版')
      if (!strength) return
      const xs = smoothed(points, 'x', radius), ys = smoothed(points, 'y', radius)
      const origin = Math.round(clip.offset + (clip.animationShift ?? 0))
      const keys = points.map(({ frame }, i) => ({ at: origin + frame - clip.start,
        x: strength * xs[i] / seq.width, y: strength * ys[i] / seq.height }))
      const previous = clip.mask?.motion ?? []
      clip.mask = {
        x: box.x / seq.width, y: box.y / seq.height, width: box.width / seq.width, height: box.height / seq.height,
        ...clip.mask, shape, enabled: true,
        motion: [...previous.filter(p => p.at < keys[0].at), ...keys, ...previous.filter(p => p.at > keys.at(-1)!.at)]
      }
      return
    }
    if (typeof targetX !== 'number' || typeof targetY !== 'number' || !Number.isFinite(targetX) || !Number.isFinite(targetY)) {
      throw new Error('请指定目标画面像素坐标 targetX、targetY')
    }
    x = targetX - box.x - box.width / 2
    y = targetY - box.y - box.height / 2
  }
  if (!strength || (!radius && args.action === 'motion.stabilize')) return
  applyAxis(clip, 'x', points, radius, strength, x)
  applyAxis(clip, 'y', points, radius, strength, y)
}
