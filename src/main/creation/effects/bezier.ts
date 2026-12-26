import type { EffectKey } from '../../../shared/creation'

type Curve = NonNullable<EffectKey['curve']>
const standard: Curve = [0.42, 0, 0.58, 1]

function polynomial(a: number, b: number, t: string) {
  return `(${t}*(${3 * a}+${t}*(${3 * (b - 2 * a)}+${t}*(${1 + 3 * (a - b)}))))`
}

// FFmpeg evaluates audio at every sample. Use exact inverses where available;
// otherwise root probes ld(0) and st(1) shares its result across Y's terms.
function expression(u: string, [x1, y1, x2, y2]: Curve) {
  if (x1 === y1 && x2 === y2) return `clip(${u},0,1)`
  const t = x1 === 0 && x2 === 0 ? `pow(${u},1/3)`
    : x1 === 0 && x2 === 1 / 3 ? `sqrt(${u})`
    : x1 === 1 / 3 && x2 === 2 / 3 ? u
    : `root(${polynomial(x1, x2, 'ld(0)')}-${u},1)`
  // Avoid semicolons inside sendcmd arguments.
  return `if(lte(${u},0),0,if(gte(${u},1),1,if(st(1,${t}),${polynomial(y1, y2, 'ld(1)')},0)))`
}

// Adjacent properties often share the time handles and progress, even when
// their value handles differ. Only the latest scalar inverse needs to survive.
let lastU: number, lastA: number, lastB: number, lastT: number

function inverse(u: number, a: number, b: number) {
  if (a === 0 && b === 0) return Math.cbrt(u)
  if (a === 0 && b === 1 / 3) return Math.sqrt(u)
  if (a === 1 / 3 && b === 2 / 3) return u
  if (a === 1 && b === 0) return (1 + Math.cbrt(2 * u - 1)) / 2
  const c1 = 3 * a, c2 = 3 * (b - 2 * a), c3 = 1 + 3 * (a - b)
  let lo = 0, hi = 1, t = u
  // Stay bracketed at flat handles. Bisect whenever Newton leaves the
  // bracket, and retain the full 52 bisections for ill-conditioned curves.
  for (let i = 0; i < 60; i++) {
    const error = t * (c1 + t * (c2 + t * c3)) - u
    if (error === 0) break
    if (error < 0) lo = t
    else hi = t
    const next = i < 8 ? t - error / (c1 + t * (2 * c2 + 3 * t * c3)) : 0
    if (next === t) break
    t = next > lo && next < hi ? next : (lo + hi) / 2
  }
  return t
}

export function bezier(u: number, curve?: Curve): number
export function bezier(u: string, curve?: Curve): string
export function bezier(u: number | string, curve: Curve = standard): number | string {
  if (typeof u === 'string') return expression(u, curve)
  if (u <= 0 || u >= 1) return u <= 0 ? 0 : 1
  const [x1, y1, x2, y2] = curve
  if (x1 === y1 && x2 === y2) return u
  if (lastU !== u || lastA !== x1 || lastB !== x2) {
    lastT = inverse(u, x1, x2)
    lastU = u; lastA = x1; lastB = x2
  }
  return lastT * (3 * y1 + lastT * (3 * (y2 - 2 * y1) + lastT * (1 + 3 * (y1 - y2))))
}
