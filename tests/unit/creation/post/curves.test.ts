import { execFileSync } from 'node:child_process'
import { expect, it } from 'vitest'
import type { Clip, EffectKey } from '../../../../src/shared/creation'
import { animated, effectFilters, mapAnimation } from '../../../../src/main/creation/effects'
import { ffmpeg, hasFFmpeg } from '../fixtures'
import { bezier } from '../../../../src/main/creation/effects/bezier'

it('相同时间手柄复用反解，保留独立的值手柄和水平切线', () => {
  for (const t of [0.001, 0.25, 0.5, 0.93, 0.999]) {
    const x = 3 * (1 - t) * t * t + t ** 3
    expect(bezier(x, [0, 0, 1, 0])).toBeCloseTo(t ** 3, 11)
    expect(bezier(x, [0, 1, 1, 1])).toBeCloseTo(1 - (1 - t) ** 3, 11)
    expect(bezier(t ** 2, [0, 0, 1 / 3, 0])).toBeCloseTo(t ** 3, 12)
  }
})

// X(t)=t³, Y(t)=1−(1−t)³. At 1/8 of the interval the value is already 7/8.
const keys: EffectKey[] = [{ at: 4, value: 0, ease: 'bezier', curve: [0, 1, 0, 1] }, { at: 12, value: 1 }]
const clip: Clip = { id: 'clip', assetId: 'source', start: 0, offset: 3, duration: 11, animation: { x: keys } }

it('贝塞尔先反解时间轴，切入、缩放和末端保持共用原关键帧', () => {
  expect(animated(clip, 'x', 0)).toBe(0)
  expect(animated(clip, 'x', 2)).toBeCloseTo(0.875, 12)
  expect(animated(clip, 'x', 10)).toBe(1)
  expect(animated({ ...clip, animationShift: 2 }, 'x', 0)).toBeCloseTo(0.875, 12)
  const animation = mapAnimation({ x: keys }, 2, 100)
  expect(animated({ ...clip, offset: 6, animation }, 'x', 4)).toBeCloseTo(87.5, 12)
  const overshoot: EffectKey = { ...keys[0], curve: [1, 2, 0, 2] }
  expect(animated({ ...clip, animation: { x: [overshoot, keys[1]] } }, 'x', 5)).toBeCloseTo(1.625, 12)
})

it('乱序、重复帧及采样舍入碰撞以后写为准，切换偏移和缩放时独立求值', () => {
  const points: EffectKey[] = [
    { at: 12, value: 8 }, { at: 6, value: 1 }, { at: 6, value: 2, ease: 'smooth' }, { at: 5, value: 4 }
  ]
  const c = { ...clip, offset: 5, animation: { x: points } }
  expect(animated(c, 'x', 0.5)).toBe(3)
  expect(animated(c, 'x', 1)).toBe(2)
  expect(animated(c, 'x', 2.5)).toBe(2.9375)
  expect(animated(c, 'x', 0, frame => Math.floor(frame / 2))).toBe(4)
  expect(animated({ ...c, offset: 9 }, 'x', 0)).toBe(5)
  expect(points.map(p => p.at)).toEqual([12, 6, 6, 5])
})

it('音量按裁边两侧完整的采样碰撞组取最后写入值及出段缓动', () => {
  const volume: EffectKey[] = [
    { at: 5, value: 10 }, { at: 1, value: 9 }, { at: 3, value: 8 },
    { at: 2, value: 4, ease: 'hold' }, { at: 0, value: 0 }, { at: 4, value: 6 }
  ]
  const c = { ...clip, offset: 0, duration: 4, animation: { volume } }
  const sample = (frame: number) => Math.floor(frame / 2) * 4
  expect(animated(c, 'volume', 'n', sample)).toBe('if(lt(n,4),lerp(0,4,((n-(0))/4)),4)')
  expect(animated(c, 'volume', 2, sample)).toBe(2)
  expect(animated(c, 'volume', 7, sample)).toBe(4)
  expect(animated(c, 'volume', 8, sample)).toBe(6)
  expect(animated(c, 'volume', 'n', () => 1)).toBe(6)
})

it('长音量曲线复用源索引，仅映射当前区间和相邻关键帧', () => {
  const volume = Array.from({ length: 8192 }, (_, at) => ({ at, value: at % 2 })).reverse()
  const c = { ...clip, offset: 4095, animationShift: 1, duration: 2, animation: { volume } }
  let calls = 0
  const sample = (frame: number) => { calls++; return frame * 100 }
  expect(animated(c, 'volume', 'n', sample)).toContain('if(lt(n,100)')
  expect(animated({ ...c, offset: 4096 }, 'volume', 25, sample)).toBe(0.75)
  expect(calls).toBeLessThan(100)
})

it('单次曲线滤镜合并分通道与主曲线，色相按度旋转并支持旁路', () => {
  const grade = { rgbCurves: { r: '0/0  .5/.8 1/1', b: '0/1 1/0' }, curve: '0/0 1/1', hue: -45 }
  expect(effectFilters({ ...clip, grade })).toEqual([
    "curves=r='0/0 0.5/0.8 1/1':b='0/1 1/0':master='0/0 1/1'", 'format=yuva444p', 'hue=h=-45', 'format=rgba'
  ])
  expect(effectFilters({ ...clip, grade: { ...grade, enabled: false } })).toEqual([])
  expect(effectFilters({ ...clip, grade: { hue: 360, rgbCurves: {} } })).toEqual([])
  expect(() => effectFilters({ ...clip, grade: { rgbCurves: { g: '0/0 0/1' } } })).toThrow('曲线')
})

it.runIf(hasFFmpeg)('FFmpeg 逐样本表达式与单帧取值相同', () => {
  const handles: EffectKey['curve'][] = [keys[0].curve, undefined, [0, 1, 1 / 3, 0], [1 / 3, 0, 2 / 3, 1], [0, 0, 1, 1]]
  const points: EffectKey[] = handles.map((curve, i) => ({ at: i * 64, value: i, ease: 'bezier', curve }))
  const duration = handles.length * 64 + 1
  points.push({ at: duration - 1, value: handles.length })
  const c = { ...clip, offset: 0, duration, animation: { x: points } }
  const expr = animated(c, 'x', 'n')
  expect(String(expr).match(/root\(/g)).toHaveLength(1)
  const samples = execFileSync(ffmpeg, ['-nostdin', '-v', 'error', '-f', 'lavfi', '-i',
    `aevalsrc='${expr}':s=48000:n=${duration}`, '-frames:a', '1', '-f', 'f64le', 'pipe:1'])
  for (let n = 0; n < duration; n++) {
    expect(samples.readDoubleLE(n * 8)).toBeCloseTo(animated(c, 'x', n) as number, 10)
  }
})

it.runIf(hasFFmpeg)('动态模糊、分通道曲线和色相按起播帧与精确预览对齐', () => {
  const c: Clip = { ...clip, grade: { rgbCurves: { r: '0/1 1/0' }, hue: 60 },
    effects: [{ kind: 'blur', value: 0, keys: keys.map(k => ({ ...k, value: k.value * 4 })) }] }
  function frames(first: number, still = false) {
    const graph = ['testsrc=s=32x24:r=1', 'format=rgba', 'trim=end_frame=1',
      `tpad=stop_mode=clone:stop=${still ? 0 : clip.duration - first - 1}`, ...effectFilters(c, 1, first, still)]
    return execFileSync(ffmpeg, ['-nostdin', '-v', 'error', '-filter_complex', graph.join(','), '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1'])
  }
  const result = frames(0), bytes = 32 * 24 * 4
  expect(frames(2)).toEqual(result.subarray(2 * bytes))
  expect(frames(2, true)).toEqual(result.subarray(2 * bytes, 3 * bytes))
})
