import { execFileSync } from 'node:child_process'
import { expect, it } from 'vitest'
import { ffmpeg, hasFFmpeg } from '../fixtures'
import { effectFilters, hasAnimatedEffects } from '../../../../src/main/creation/effects'
import type { Clip, Sequence } from '../../../../src/shared/creation'
import { motionEdit } from '../../../../src/main/creation/motion-edit'

const picture: Clip = { id: 'v', assetId: 'asset', start: 10, duration: 5, offset: 6, animationShift: -2,
  link: 'pair', groupId: 'group', y: 3, animation: { x: [{ at: 4, value: 0 }, { at: 8, value: 8 }], opacity: [{ at: 5, value: 0.5 }] } }
const seq: Sequence = { id: 's', name: 's', width: 100, height: 80, fps: 24, fpsDen: 1, sampleRate: 48000, updatedAt: 0,
  tracks: [
    { id: 'V', name: 'V', kind: 'video', start: 0, duration: 15, clips: [picture] },
    { id: 'A', name: 'A', kind: 'audio', start: 0, duration: 15, clips: [
      { id: 'a', assetId: 'asset', start: 10, duration: 5, offset: 6, link: 'pair', groupId: 'group' }
    ] }
  ] }
const motion = [0, 6, 0].map((x, i) => ({ frame: 11 + i, x, y: -x, error: 0 }))
const args = { action: 'motion.stabilize', clipId: 'v', motion, radius: 1 }

it('防抖叠加到裁边后的曲线，保留其他属性、组和配对原声', () => {
  const result = motionEdit(seq, { ...args, strength: 0.5 })
  const clip = result.tracks[0].clips[0]
  expect(clip.animation?.x?.map(k => [k.at, k.value])).toEqual([[4, 0], [5, 3.5], [6, 2], [7, 7.5], [8, 8]])
  expect(clip.animation?.y?.map(k => k.value)).toEqual([3, 1.5, 5, 1.5, 3])
  expect(clip.animation?.opacity).toEqual(picture.animation?.opacity)
  expect(clip).toMatchObject({ link: 'pair', groupId: 'group' })
  expect(result.tracks[1]).toEqual(seq.tracks[1])
  expect(picture.animation?.x).toHaveLength(2)
})

it('重构图按选框中心和画面像素定位，可平滑或精确跟随', () => {
  const reframe = { ...args, action: 'motion.reframe', region: { x: 10, y: 20, width: 20, height: 10 } }
  const smooth = motionEdit(seq, reframe).tracks[0].clips[0].animation!
  expect(smooth.x?.map(k => k.value)).toEqual([0, 29, 32, 33, 8])
  expect(smooth.y?.map(k => k.value)).toEqual([3, 21, 20, 21, 3])
  const exact = motionEdit(seq, { ...reframe, radius: 0, targetX: 20, targetY: 25 }).tracks[0].clips[0].animation!
  expect(exact.x?.map(k => k.value)).toEqual([0, 2, -2, 6, 8])
})

const follow = { ...args, action: 'motion.mask', radius: 0, region: { x: 10, y: 20, width: 20, height: 10 } }

it('选区创建椭圆蒙版，位移按画幅归一化并使用裁边后的动画时钟', () => {
  const clip = motionEdit(seq, follow).tracks[0].clips[0]
  expect(clip.mask).toMatchObject({ shape: 'ellipse', x: 0.1, y: 0.25, width: 0.2, height: 0.125,
    motion: [{ at: 5, x: 0, y: 0 }, { at: 6, x: 0.06, y: -0.075 }, { at: 7, x: 0, y: 0 }] })
  expect(clip.animation).toEqual(picture.animation)
  expect(picture.mask).toBeUndefined()
  expect(hasAnimatedEffects(clip)).toBe(true)
  expect(hasAnimatedEffects({ ...clip, mask: { ...clip.mask!, enabled: false } })).toBe(false)
})

it('已有矩形保留几何、反选、羽化及区间外关键帧，平滑与强度只调整位移', () => {
  const mask = { shape: 'box' as const, x: 0.5, y: 0, width: 0.25, height: 1, invert: true, feather: 0.1 }
  const first = { at: 4, x: 0.1, y: 0 }, last = { at: 8, x: 0, y: 0.2 }
  const source = { ...picture, mask: { ...mask, motion: [first, { ...first, at: 6 }, last] } }
  const input = { ...seq, tracks: [{ ...seq.tracks[0], clips: [source] }] }
  const clip = motionEdit(input, { ...follow, radius: 1, strength: 0.5 }).tracks[0].clips[0]
  expect(clip.mask).toMatchObject({ ...mask, motion: [first, { at: 5, x: 0.015, y: -0.01875 },
    { at: 6, x: 0.01, y: -0.0125 }, { at: 7, x: 0.015, y: -0.01875 }, last] })
})

it.runIf(hasFFmpeg)('跟踪蒙版在完整输出、中途播放和静帧预览的透明度一致', () => {
  const clip = motionEdit(seq, { ...follow, shape: 'box' }).tracks[0].clips[0]
  const size = seq.width * seq.height * 4
  const render = (local: number, still = false) => execFileSync(ffmpeg, ['-nostdin', '-v', 'error', '-f', 'rawvideo',
    '-s', '100x80', '-pix_fmt', 'rgba', '-i', 'pipe:0', '-vf', effectFilters(clip, 0, local, still).join(','),
    '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1'], { input: Buffer.alloc(size * (still ? 1 : clip.duration - local), 255) })
  const all = render(0), frame = all.subarray(2 * size, 3 * size)
  expect(render(1).equals(all.subarray(size))).toBe(true)
  expect(render(2, true).equals(frame)).toBe(true)
  expect(frame[(14 * seq.width + 16) * 4 + 3]).toBe(255)
  expect(frame[(20 * seq.width + 10) * 4 + 3]).toBe(0)
})

it('锁定画面、音频目标或断帧时保留原片段', () => {
  expect(() => motionEdit({ ...seq, tracks: [{ ...seq.tracks[0], locked: true }] }, args)).toThrow('解锁')
  expect(() => motionEdit(seq, { ...args, clipId: 'a' })).toThrow('画面')
  expect(() => motionEdit(seq, { ...args, motion: [motion[0], motion[2]] })).toThrow('连续')
})
