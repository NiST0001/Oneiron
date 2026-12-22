import { mkdtemp, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { hasFFmpeg, media } from '../fixtures'
import { renderClipThumbnails } from '../../../../src/main/creation/thumbnails'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'

it.runIf(hasFFmpeg)('渲染时间线视频片段缩略图条并复用缓存', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-thumbs-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  await media('-f', 'lavfi', '-i', 'testsrc2=size=64x36:rate=10:duration=1',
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
        width: 64, height: 36, duration: 1, fps: 10, audioStreams: 0, folder: '', tags: [], updatedAt: 1 }] },
  }
  const first = await renderClipThumbnails(open, 's', 'v', 'c', 3, 64, 36)
  expect(first).toMatchObject({ count: 3, order: [0, 1, 2], width: 64, height: 36 })
  expect((await stat(first.file)).size).toBeGreaterThan(0)
  const again = await renderClipThumbnails(open, 's', 'v', 'c', 3, 64, 36)
  expect(again.file).toBe(first.file)
  await media('-y', '-i', first.file, '-f', 'rawvideo', '-pix_fmt', 'rgb24', join(root, 'tiles.raw'))
  expect((await stat(join(root, 'tiles.raw'))).size).toBe(64 * 3 * 36 * 3)
})
