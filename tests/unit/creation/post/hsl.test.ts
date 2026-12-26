import { execFileSync } from 'node:child_process'
import { expect, it } from 'vitest'
import type { Clip } from '../../../../src/shared/creation'
import { effectFilters } from '../../../../src/main/creation/effects'
import { ffmpeg, hasFFmpeg } from '../fixtures'

const clip: Clip = { id: 'hsl', assetId: 'source', start: 0, offset: 0, duration: 1 }
const red = { range: 'reds', hue: 60, saturation: 0, lightness: 0 } as const

it('分色合并成一次 RGB 处理，旁路或全零时跳过', () => {
  const grade = { hsl: [red, { ...red, range: 'yellows' as const, hue: -90 }] }
  const filters = effectFilters({ ...clip, grade })
  expect(filters).toEqual(['format=gbrap', expect.stringContaining(":a='alpha(X,Y)':i=nearest"), 'format=rgba'])
  expect(effectFilters({ ...clip, grade: { ...grade, enabled: false } })).toEqual([])
  expect(effectFilters({ ...clip, grade: { hsl: [{ ...red, hue: 0 }] } })).toEqual([])
  for (const hsl of [[red, red], [{ ...red, hue: 181 }], [{ ...red, saturation: -1.01 }], [{ ...red, lightness: NaN }]]) {
    expect(() => effectFilters({ ...clip, grade: { hsl } })).toThrow('HSL')
  }
})

it.runIf(hasFFmpeg)('分色按原色相插值，红跨色环，保留灰阶、原透明度和抠像结果', () => {
  const source: Clip = { ...clip, grade: { hsl: [red, { ...red, range: 'yellows', hue: -60 },
    { ...red, range: 'greens', hue: 0, saturation: -1 }, { ...red, range: 'blues', hue: 0, lightness: -0.5 }] },
    key: { color: '#00FFFF', similarity: 0.01, blend: 0 } }
  const row = [240, 0, 0, 15, 240, 120, 0, 63, 240, 0, 120, 127, 240, 240, 0, 129,
    0, 240, 0, 175, 0, 0, 240, 200, 80, 80, 80, 230, 0, 255, 255, 255]
  const result = execFileSync(ffmpeg, ['-nostdin', '-v', 'error', '-f', 'rawvideo', '-s', '8x2', '-pix_fmt', 'rgba', '-i', 'pipe:0',
    '-vf', effectFilters(source).join(','), '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1'], { input: Buffer.from([...row, ...row]) })
  expect([...result.subarray(0, row.length)]).toEqual([240, 240, 0, 15, 240, 120, 0, 63, 240, 0, 0, 127, 240, 0, 0, 129,
    120, 120, 120, 175, 0, 0, 120, 200, 80, 80, 80, 230, 0, 255, 255, 0])
})
