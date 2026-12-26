import { expect, it } from 'vitest'
import { mixAudio } from '../../../../src/main/creation/mix'
import type { Clip } from '../../../../src/shared/creation'

const clock = { sampleRate: 48000, fps: 25, fpsDen: 1 }
const clip: Clip = { id: 'c', assetId: 'voice', start: 0, duration: 150, offset: 0 }

it('对白增强只处理开启的片段，位于降噪之后和用户均衡、音量之前', () => {
  const voice = { ...clip, voiceEnhance: true, denoise: true, bass: -2, volume: 0.8 }
  const graph = mixAudio(clock, [voice, clip], 150, () => 0)
  expect(graph).toMatch(/afftdn=.*highpass=f=80,equalizer=f=3000:.*acompressor=.*bass=g=-2,volume=0.8/)
  expect(graph.match(/acompressor=/g)).toHaveLength(1)
  expect(mixAudio(clock, [{ ...clip, voiceEnhance: false }], 150, () => 0))
    .toBe(mixAudio(clock, [clip], 150, () => 0))
})

it('从中间播放保留对白滤镜历史，处理后裁到同一采样点', () => {
  const seek: number[] = []
  const graph = mixAudio(clock, [{ ...clip, voiceEnhance: true }, clip], 150,
    (_, base) => seek.push(base) - 1, 4 * clock.sampleRate)
  expect(seek).toEqual([0, 144000])
  expect(graph).toMatch(/acompressor=.*atrim=start_sample=192000,asetpts=N\/SR\/TB,adelay=0S/)
  expect(graph).toContain('atrim=end_sample=96000[sound]')
})
