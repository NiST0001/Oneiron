import { expect, it } from 'vitest'
import { captionFilters } from '../../../../src/main/creation/captions'
import type { Caption, Sequence } from '../../../../src/shared/creation'
import { hasFFmpeg, media } from '../fixtures'

function sequence(patch: Partial<Caption> = {}): Sequence {
  return {
    id: 's', name: '短片', tracks: [], width: 200, height: 100, fps: 30, fpsDen: 1, sampleRate: 48000, updatedAt: 0,
    captions: [{ id: 'a', start: 10, duration: 6, text: 'AB', size: 26, highlightColor: '#FF0000', ...patch }]
  }
}

const ink = (seq: Sequence, frame: number) => captionFilters(seq, frame).map(filter => filter.match(/fontcolor=(#[\da-f]+)/i)?.[1])

it('均分可见字素的时长，空格和换行保留排版；普通字幕沿单次 drawtext', () => {
  const seq = sequence({ text: '你 e\u0301\n👩‍🚀' })
  expect(ink(seq, 10)).toEqual(['#FF0000', '#FFFFFF', '#FFFFFF'])
  expect(ink(seq, 12)).toEqual(['#FF0000', '#FF0000', '#FFFFFF'])
  expect(ink(seq, 14)).toEqual(['#FF0000', '#FF0000', '#FF0000'])
  expect(ink(seq, 16)).toEqual([])
  expect(ink(sequence({ highlightColor: undefined }), 12)).toEqual(['#FFFFFF'])
})

it('逐词相对帧支持延迟开唱和重复词，节选从原字幕时钟接续', () => {
  const seq = sequence({ text: 'go go', words: [{ at: 1, text: 'go' }, { at: 4, text: 'go' }] })
  expect(ink(seq, 10)).toEqual(Array(4).fill('#FFFFFF'))
  expect(ink(seq, 13)).toEqual(['#FF0000', '#FF0000', '#FFFFFF', '#FFFFFF'])
  expect(ink(seq, 14)).toEqual(Array(4).fill('#FF0000'))
  expect(captionFilters(seq, undefined, 13).filter(f => f.includes("enable='between(n,1,2)'"))).toHaveLength(2)
  expect(() => captionFilters(sequence({ highlightColor: '#FFFFFF,negate' }))).toThrow('字幕')
})

it.runIf(hasFFmpeg)('FFmpeg 逐字变色前后的像素与静帧一致，字形位置保持', async () => {
  const seq = sequence()
  const pixels = (frame?: number) => media('-filter_complex',
    `color=black:s=200x100,format=rgb24,${captionFilters(seq, frame, 12).join(',')}[out]`,
    '-map', '[out]', '-frames:v', frame === undefined ? '2' : '1', '-f', 'rawvideo', '-')
  const before = await pixels(12), after = await pixels(13)
  expect(before.equals(after)).toBe(false)
  expect(before.filter((_, i) => i % 3 === 0)).toEqual(after.filter((_, i) => i % 3 === 0))
  expect((await pixels()).equals(Buffer.concat([before, after]))).toBe(true)
})
