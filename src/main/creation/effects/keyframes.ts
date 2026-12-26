import type { Clip, EffectKey } from '../../../shared/creation'
import { bezier } from './bezier'

type Animation = NonNullable<Clip['animation']>
type Motion = NonNullable<NonNullable<Clip['mask']>['motion']>
// Local frame -> local sample, monotonically nondecreasing after rounding.
type Position = (frame: number) => number

export function numeric(value: number): number {
  if (!Number.isFinite(value)) throw new Error('片段动画与效果参数须为数值')
  return value
}

export function animated(clip: Clip, property: keyof Animation, clock: number | string, position?: Position, first = 0): number | string {
  const keys = clip.animation?.[property]
  if (!keys?.length) return numeric(clip[property] ?? (property === 'x' || property === 'y' || property === 'rotation' ? 0 : 1))
  return curve(clip, keys, clock, position, first)
}

// Coordinates use sequence pixels; scale is relative to the fitted source.
export function mapAnimation(keys: Animation, ratio: number, fit = 1, scale = 1) {
  return Object.fromEntries(Object.entries(keys).map(([name, points]) => {
    const factor = name === 'x' || name === 'y' ? fit : name === 'scale' ? scale : 1
    return [name, points.map(p => ({ ...p, at: Math.round(p.at * ratio), value: p.value * factor }))]
  }))
}

// A project edit publishes new arrays. Share source-time ordering across cuts of
// that snapshot, never a clip's offset, sample clock or emitted expression.
type Index = { points: EffectKey[], order?: Map<EffectKey, number> }
const indexes = new WeakMap<EffectKey[], Index>()
const motions = new WeakMap<Motion, Pick<Animation, 'x' | 'y'>>()

export function motionKeys(points: Motion, axis: 'x' | 'y'): EffectKey[] {
  let axes = motions.get(points)
  if (!axes) motions.set(points, axes = {})
  return axes[axis] ??= points.map(p => ({ at: p.at, value: p[axis] }))
}

// Stable sort keeps the last write at each source frame.
function ordered(keys: EffectKey[]): EffectKey[] {
  for (let i = 1; i < keys.length; i++) {
    if (keys[i].at <= keys[i - 1].at) {
      return keys.toSorted((a, b) => a.at - b.at).filter((p, j, all) => p.at !== all[j + 1]?.at)
    }
  }
  return keys
}

function validate({ at, value }: EffectKey) {
  if (!Number.isSafeInteger(at) || at < 0) throw new Error('动画位置须为非负整数帧')
  numeric(value)
}

function index(keys: EffectKey[]): Index {
  const cached = indexes.get(keys)
  if (cached) return cached
  for (const key of keys) validate(key)
  const result: Index = { points: ordered(keys) }
  indexes.set(keys, result)
  return result
}

// An outgoing key owns the easing up to the next key. Use the same upper
// bound for random preview seeks and both ends of a balanced FFmpeg tree.
export function curve(clip: Clip, keys: EffectKey[], clock: number | string, position?: Position, first = 0): number | string {
  const offset = clip.offset + (clip.animationShift ?? 0)
  const source = index(keys)
  const { points } = source
  const at = (i: number) => position ? position(points[i].at - offset) : points[i].at - offset
  if (points.length === 1 || (position && at(0) === at(points.length - 1))) return keys[keys.length - 1].value

  function segment(time: number) {
    let lo = 0, hi = points.length
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2)
      if (at(mid) <= time) lo = mid + 1
      else hi = mid
    }
    return lo
  }

  // Each leaf touches just the two adjacent sample groups. Source order only
  // differs from write order for unsorted input, including ties outside a cut.
  function key(i: number, step: -1 | 1) {
    let winner = points[i]
    if (!position || !winner || (points === keys && step < 0)) return winner
    const time = at(i)
    for (i += step; points[i] && at(i) === time; i += step) {
      if (points !== keys) {
        const order = source.order ??= new Map(keys.map((key, j) => [key, j]))
        if (order.get(points[i])! < order.get(winner)!) continue
      }
      winner = points[i]
    }
    return winner
  }

  function interval(lo: number, hi: number): number | string {
    if (lo < hi) {
      const mid = Math.floor((lo + hi) / 2), time = at(mid)
      let left = mid, right = mid + 1
      if (position) {
        while (left > lo && at(left - 1) === time) left--
        while (right < hi && at(right) === time) right++
      }
      return `if(lt(${clock},${time}),${interval(lo, left)},${interval(right, hi)})`
    }
    const a = key(lo - 1, -1), b = key(lo, 1)
    if (!a) return b.value
    if (!b || a.ease === 'hold' || a.value === b.value) return a.value
    const start = at(lo - 1), span = at(lo) - start
    if (typeof clock === 'number') {
      const u = (clock - start) / span
      const amount = a.ease === 'bezier' ? bezier(u, a.curve) : a.ease === 'smooth' ? u * u * (3 - 2 * u) : u
      return a.value + (b.value - a.value) * amount
    }
    const u = `((${clock}-(${start}))/${span})`
    const amount = a.ease === 'bezier' ? bezier(u, a.curve) : a.ease === 'smooth' ? `${u}*${u}*(3-2*${u})` : u
    return `lerp(${a.value},${b.value},${amount})`
  }

  if (typeof clock === 'number') {
    const i = segment(clock)
    return interval(i, i)
  }
  const lo = segment(first), hi = segment((position ? position(clip.duration) : clip.duration) - 1)
  const result = interval(lo, hi)
  // A seek into a constant tail still needs aeval's double-precision multiply.
  return first && typeof result === 'number' && segment(0) < lo ? String(result) : result
}
