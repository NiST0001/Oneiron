import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'
import * as programs from '../../../../src/main/creation/programs'
import { livePlan, renderSequence } from '../../../../src/main/creation/render'
import { hasFFmpeg, mediaCommand, mediaRoot } from '../fixtures'

afterEach(() => { vi.restoreAllMocks() })

function project(root = '.'): OpenProject {
  const span = { start: 0, duration: 10 }
  const sequence: Sequence = { id: 's', name: '', width: 1920, height: 1080, fps: 10, fpsDen: 1, sampleRate: 48000, updatedAt: 1,
    tracks: ['photo', 'a', 'b'].map(id => ({ id, name: id, kind: id === 'photo' ? 'video' : 'audio', ...span,
      solo: id === 'a', clips: [{ id, assetId: id, ...span, offset: 0, opacity: 0.5 }] })) }
  return { entry: { id: 'p', name: '', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: '', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], sequences: [sequence], jobs: [],
      assets: ['photo', 'a', 'b'].map(id => ({ id, name: id, path: id === 'photo' ? 'photo.png' : `${id}.wav`,
        kind: id === 'photo' ? 'image' : 'audio', tags: [], folder: '', updatedAt: 1 })) } }
}

it('硬编使用指定编码器和码率，监看尺寸独立于时间线与导出', async () => {
  const open = project()
  const run = vi.spyOn(programs, 'runMedia').mockResolvedValue({ exitCode: 0, durationMs: 1, cancelled: false, timedOut: false })
  expect(livePlan(open, 's')).toMatchObject({ width: 960, height: 540 })
  expect(livePlan(open, 's', undefined, 2, 640)).toMatchObject({ start: 2, width: 640, height: 360 })
  for (const codec of ['h264_nvenc', 'h264_amf', 'h264_qsv', 'h264_videotoolbox']) {
    await renderSequence(open, 's', 'out.mp4', { codec, bitrateKbps: 4000 })
    expect(run.mock.lastCall![2]).toEqual(expect.arrayContaining([codec, '-b:v', '4000k', 'nv12', 'aac']))
  }
  await renderSequence(open, 's', 'out.mp4')
  expect(run.mock.lastCall![2]).toContain('libx264')
  expect(run.mock.lastCall![2]).not.toContain('-b:v')
})

it('动图只读画面，WAV 单轨绕开其他独奏轨及画面，按采样时钟剪切', async () => {
  const open = project()
  const run = vi.spyOn(programs, 'runMedia').mockResolvedValue({ exitCode: 0, durationMs: 1, cancelled: false, timedOut: false })
  for (const codec of ['gif', 'webp']) {
    await renderSequence(open, 's', `out.${codec}`, { codec })
    const args = run.mock.lastCall![2]
    expect(args).toContain(codec === 'gif' ? 'gif' : 'libwebp_anim')
    expect(args.join(' ')).not.toMatch(/\.wav|\[stereo\]/)
  }
  await renderSequence(open, 's', 'out.wav', { codec: 'wav', audioTrackId: 'b', start: 2, end: 5 })
  const args = run.mock.lastCall![2].join(' ')
  expect(args).toContain('b.wav')
  expect(args).toContain('pcm_s24le')
  expect(args).toContain('atrim=start_sample=9600')
  expect(args).toContain('atrim=end_sample=24000')
  expect(args).not.toMatch(/a\.wav|photo\.png|-c:v|color=black/)
  await expect(renderSequence(open, 's', 'out.wav', { codec: 'wav', audioTrackId: 'photo' })).rejects.toThrow('音轨')
})

it.runIf(hasFFmpeg)('透明 ProRes 4444 保留画布、补边与片段半透明度', async () => {
  const root = await mediaRoot('oneiron-alpha-', 'ffmpeg'), media = mediaCommand({ cwd: root })
  const open = project(root), sequence = open.project.sequences[0]
  sequence.width = 64; sequence.height = 48
  sequence.tracks = sequence.tracks.slice(0, 1)
  await media('-f', 'lavfi', '-i', 'color=red:s=48x48', '-frames:v', '1', 'photo.png')
  for (const colorSpace of ['default', 'bt709']) {
    const file = `${colorSpace}.mov`
    await renderSequence(open, 's', file, { codec: 'prores_4444', width: 64, height: 64, colorSpace })
    const alpha = await media('-i', file, '-vf', 'alphaextract,format=gray', '-frames:v', '1', '-f', 'rawvideo', '-')
    expect(alpha[32]).toBeLessThan(5)
    expect(alpha[32 * 64]).toBeLessThan(5)
    expect(Math.abs(alpha[32 * 64 + 32] - 128)).toBeLessThan(5)
  }
})
