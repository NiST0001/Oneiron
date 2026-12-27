import { stat } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { hasFFmpeg, media, mediaRoot } from '../fixtures'
import * as programs from '../../../../src/main/creation/programs'
import { renderClipThumbnails } from '../../../../src/main/creation/thumbnails'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'

async function fixture(fps = 10, duration = 1) {
  const root = await mediaRoot('oneiron-thumbs-', 'ffmpeg')
  await media('-f', 'lavfi', '-i', `testsrc2=size=64x36:rate=${fps}:duration=${duration}`,
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p', join(root, 'clip.mp4'))
  const sequence: Sequence = {
    id: 's', name: '测试片', width: 64, height: 36, fps: 10, fpsDen: 1, sampleRate: 48000, updatedAt: 1,
    tracks: [{ id: 'v', name: '', kind: 'video', start: 0, duration: 10, clips: [
      { id: 'c', assetId: 'a', start: 0, duration: 10, offset: 0 },
    ] }],
  }
  const open: OpenProject = {
    entry: { id: 'p', name: '测试', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: '测试', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [],
      sequences: [sequence], assets: [{ id: 'a', name: 'clip.mp4', kind: 'video', path: 'clip.mp4',
        width: 64, height: 36, duration, fps, audioStreams: 0, folder: '', tags: [], updatedAt: 1 }] },
  }
  return { root, open, sequence }
}

it.runIf(hasFFmpeg)('渲染时间线视频片段缩略图条并复用缓存', async () => {
  const { open } = await fixture()
  const run = vi.spyOn(programs, 'runMedia')
  const first = await renderClipThumbnails(open, 's', 'v', 'c', 3, 64, 36)
  expect(first).toMatchObject({ count: 3, order: [0, 1, 2], width: 64, height: 36 })
  expect((await stat(first.file)).size).toBeGreaterThan(0)
  const again = await renderClipThumbnails(open, 's', 'v', 'c', 3, 64, 36)
  expect(again.file).toBe(first.file)
  expect(run).toHaveBeenCalledTimes(1)
  expect(run.mock.calls[0][2].filter(arg => arg === '-i')).toHaveLength(1)
  expect(await media('-i', first.file, '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-')).toHaveLength(64 * 3 * 36 * 3)
})

it.runIf(hasFFmpeg)('非零定位落在视频起始前时用首帧补齐，后续密集采样保持原时间', async () => {
  const { root, open, sequence } = await fixture(10, 3)
  const source = join(root, 'delayed.mp4')
  await media('-itsoffset', '4', '-i', join(root, 'clip.mp4'), '-f', 'lavfi', '-i', 'anullsrc=d=7',
    '-c:v', 'copy', '-c:a', 'aac', source)
  open.project.assets[0].path = 'delayed.mp4'
  const track = sequence.tracks[0]
  track.duration = 30
  Object.assign(track.clips[0], { duration: 30, offset: 30 })
  const sheet = await renderClipThumbnails(open, 's', 'v', 'c', 3, 64, 36)
  const raw = ['-f', 'rawvideo', '-pix_fmt', 'rgb24', '-']
  const expected = await media('-i', source, '-vf',
    `fps=10:start_time=0,select='eq(n\\,30)+eq(n\\,40)+eq(n\\,50)',setpts=N,tile=3x1`, '-frames:v', '1', ...raw)
  expect((await media('-i', sheet.file, ...raw)).equals(expected)).toBe(true)
})

it.runIf(hasFFmpeg)('变速倒放按稀疏源帧分段定位，缩略图逐像素匹配连续解码的有理帧率采样', async () => {
  const { root, open, sequence } = await fixture(24, 42)
  sequence.fps = 30000
  sequence.fpsDen = 1001
  const track = sequence.tracks[0]
  track.duration = 1200
  Object.assign(track.clips[0], { duration: 1200, offset: 13, speed: 2, speedKeys: [{ at: 600, speed: -2 }] })
  const run = vi.spyOn(programs, 'runMedia')
  const sheet = await renderClipThumbnails(open, 's', 'v', 'c', 6, 64, 36)
  expect(sheet.order).toEqual([0, 2, 4, 5, 3, 1])
  const args = run.mock.calls.at(-1)![2]
  expect(args.filter((_, i) => args[i - 1] === '-ss')).toEqual(['0', '12', '26', '39'])
  const frames = [13, 412, 413, 812, 813, 1212]
  const select = frames.map(n => `eq(n\\,${n})`).join('+')
  const raw = ['-f', 'rawvideo', '-pix_fmt', 'rgb24', '-']
  const expected = await media('-i', join(root, 'clip.mp4'), '-vf',
    `fps=30000/1001:start_time=0,select='${select}',setpts=N,tile=6x1`, '-frames:v', '1', ...raw)
  const actual = await media('-i', sheet.file, ...raw)
  expect(actual.equals(expected)).toBe(true)
})
