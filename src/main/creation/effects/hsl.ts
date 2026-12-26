import type { Clip } from '../../../shared/creation'

type Bands = NonNullable<NonNullable<Clip['grade']>['hsl']>
const ranges = ['reds', 'yellows', 'greens', 'cyans', 'blues', 'magentas'] as const

// Hue is measured in sixths of a turn. All bands sample the same unshifted
// hue so an edit moving red into yellow never picks up a second correction.
export function hslChannels(bands: Bands = []): string[] | undefined {
  const byRange = new Map(bands.map(band => [band.range, band]))
  if (byRange.size !== bands.length) throw new Error('HSL 每个色段只填写一次')
  for (const { range, hue, saturation, lightness } of bands) {
    if (!ranges.includes(range)) throw new Error('未知的 HSL 色段')
    if (![hue, saturation, lightness].every(Number.isFinite) || Math.abs(hue) > 180 || Math.abs(saturation) > 1 || Math.abs(lightness) > 1) {
      throw new Error('HSL 色相范围为 −180° 至 180°，饱和度与明度范围为 −1 至 1')
    }
  }
  function shift(field: 'hue' | 'saturation' | 'lightness'): string {
    const terms: string[] = []
    ranges.forEach((range, i) => {
      const value = byRange.get(range)?.[field]
      if (!value) return
      const distance = i ? `abs(ld(5)-${i})` : 'min(ld(5),6-ld(5))'
      terms.push(`(${value})*max(0,1-${distance})`)
    })
    return terms.join('+')
  }
  const hue = shift('hue'), saturation = shift('saturation'), lightness = shift('lightness')
  if (!hue && !saturation && !lightness) return

  // geq registers: RGB (0–2), max and chroma (3–4), HSL (5–7), change (8).
  const source = 'st(0,r(X,Y));st(1,g(X,Y));st(2,b(X,Y));st(3,max(ld(0),max(ld(1),ld(2))));st(4,ld(3)-min(ld(0),min(ld(1),ld(2))))'
  const hsl = [
    'st(5,mod(6+if(eq(ld(3),ld(0)),(ld(1)-ld(2))/ld(4),if(eq(ld(3),ld(1)),2+(ld(2)-ld(0))/ld(4),4+(ld(0)-ld(1))/ld(4))),6))',
    'st(7,(ld(3)-ld(4)/2)/255)',
    'st(6,ld(4)/(255*(1-abs(2*ld(7)-1))))'
  ]
  // Negative changes approach zero, positive changes approach one.
  for (const [reg, change] of [[6, saturation], [7, lightness]] as const) {
    if (change) hsl.push(`st(8,${change})`, `st(${reg},lerp(ld(${reg}),gt(ld(8),0),abs(ld(8))))`)
  }
  if (hue) hsl.push(`st(5,ld(5)+6+(${hue})/60)`)
  hsl.push('st(4,(1-abs(2*ld(7)-1))*ld(6))')
  return [0, 4, 2].map((offset, i) => {
    const primary = `clip(abs(mod(ld(5)+${offset},6)-3)-1,0,1)`
    const rgb = `round(255*clip(ld(7)+ld(4)*(${primary}-0.5),0,1))`
    return `${source};if(ld(4),(${hsl.join(';')};${rgb}),ld(${i}))`
  })
}
