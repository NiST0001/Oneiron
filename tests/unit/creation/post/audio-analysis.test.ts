import { utimes } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { expect, it, vi } from 'vitest'
import * as programs from '../../../../src/main/creation/programs'
import { align } from '../../../../src/main/creation/audio-analysis/correlation'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'
import { analyzeAudio } from '../../../../src/main/creation/audio-analysis'
import { hasFFmpeg, media, mediaRoot } from '../fixtures'

const local = it.runIf(hasFFmpeg)

async function fixture() {
  const root = await mediaRoot('oneiron 音频分析-', 'ffmpeg')
  const sequence: Sequence = { id: 's', name: '', width: 64, height: 48, fps: 30_000, fpsDen: 1001,
    sampleRate: 48000, updatedAt: 1, bus: { volume: 0.5 }, tracks: [
      { id: 'track', name: '', kind: 'audio', start: 0, duration: 90,
        clips: [{ id: 'c', assetId: 'pulse', start: 6, duration: 75, offset: 0 }] }
    ] }
  const open: OpenProject = {
    entry: { id: 'p', name: 'p', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: 'p', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [], sequences: [sequence],
      assets: [{ id: 'pulse', name: 'pulse', kind: 'audio', path: 'pulse.wav', tags: [], folder: '', updatedAt: 1 }] }
  }
  // Four 100 ms bursts, starting at 0.5 s. Opposite channels would cancel in a mono downmix.
  const pulse = '0.5*gte(n,24000)*lt(mod(n,24000),4800)'
  await media('-f', 'lavfi', '-i', `aevalsrc='${pulse}|-${pulse}':s=48000:d=2.5`, '-c:a', 'pcm_f32le', join(root, 'pulse.wav'))
  return { open, sequence }
}

local('按素材时钟返回尾部静音、候选节拍与峰值；混音包含片段起点及总线增益', async () => {
  const { open, sequence } = await fixture()
  expect(await analyzeAudio(open, sequence, { mode: 'silence', assetId: 'pulse' })).toMatchObject({
    intervals: [{ start: 0, end: 14 }, { start: 18, end: 29 }, { start: 33, end: 44 }, { start: 48, end: 59 }, { start: 63, end: 74 }],
    peakDb: -6.02, peakFrame: 14
  })
  expect(await analyzeAudio(open, sequence, { mode: 'beats', assetId: 'pulse' })).toMatchObject({ beats: [15, 30, 45, 60], bpm: 120 })
  expect(await analyzeAudio(open, sequence, { mode: 'levels' })).toMatchObject({ durationFrames: 6 + 75, peakDb: -12.04, peakFrame: 20 })
})

local('混音分析保留画面时长，跳过缺失的图像输入及视频滤镜', async () => {
  const { open, sequence } = await fixture()
  sequence.tracks.push({ id: 'video', name: '', kind: 'video', start: 0, duration: 100,
    clips: [{ id: 'lost', assetId: 'missing', start: 0, duration: 100, offset: 0 }] })
  expect(await analyzeAudio(open, sequence, { mode: 'levels' })).toMatchObject({ durationFrames: 100, peakDb: -12.04 })
})

local('同步偏移为目标需移动的帧数，交换两端反号，静音无匹配', async () => {
  const { open, sequence } = await fixture()
  expect(await analyzeAudio(open, sequence, { mode: 'sync', assetId: 'pulse' })).toMatchObject({ offsetFrames: 6 })
  expect(await analyzeAudio(open, sequence, { mode: 'sync', referenceId: 'pulse' })).toMatchObject({ offsetFrames: -6 })
  sequence.bus = { volume: 0 }
  expect(await analyzeAudio(open, sequence, { mode: 'sync', assetId: 'pulse' })).toMatchObject({ offsetFrames: null, correlation: 0 })
  expect(await analyzeAudio(open, sequence, { mode: 'levels' })).toMatchObject({ peakDb: null, peakFrame: null, rmsDb: null })
})

local('并行请求、跨模式共享解码；阈值与帧率重新投影，原件变化重新解码', async () => {
  const { open, sequence } = await fixture()
  const run = vi.spyOn(programs, 'runMedia')
  try {
    const assetId = 'pulse'
    await Promise.all(['levels', 'beats', 'silence'].map(mode => analyzeAudio(open, sequence, { mode, assetId })))
    await analyzeAudio(open, sequence, { mode: 'sync', assetId, referenceId: assetId })
    sequence.fps = 24; sequence.fpsDen = 1
    expect(await analyzeAudio(open, sequence, { mode: 'silence', assetId, minFrames: 10 })).toMatchObject({
      intervals: [{ start: 0, end: 12 }]
    })
    expect(await analyzeAudio(open, sequence, { mode: 'silence', assetId, thresholdDb: -5 })).toMatchObject({
      intervals: [{ start: 0, end: 60 }]
    })
    expect(run).toHaveBeenCalledTimes(1)
    await utimes(join(dirname(open.entry.file), 'pulse.wav'), 1, 1)
    await analyzeAudio(open, sequence, { mode: 'levels', assetId })
    expect(run).toHaveBeenCalledTimes(2)
  } finally { run.mockRestore() }
})

it('长音频逐个偏移量匹配：高能量分散假峰与跨块的精确起点', () => {
  const a = new Float64Array(100_000), b = new Float64Array(101_000)
  for (let i = 0; i < a.length; i += 997) {
    a[i] = 1
    b[i + 137] = 1
    b[i + 400] = b[i + 401] = 0.8
  }
  expect(align(a, b, 500).lag).toBe(137)
  expect(align(b, a, 500).lag).toBe(-137)
  expect(align(a, b, 136)).toEqual({ lag: 0, score: 0 })
})
