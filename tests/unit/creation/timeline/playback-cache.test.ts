import { copyFile, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { planExport, renderPlayback, renderSequence } from '../../../../src/main/creation/render'
import type { OpenProject } from '../../../../src/shared/creation'
import { exec, ffprobe, hasMediaTools, mediaCommand, mediaRoot } from '../fixtures'

it.runIf(hasMediaTools)('有状态母线区间取整片混音的采样切片，缓存跟随前后素材，排队后可改用副本', async () => {
  const root = await mediaRoot('oneiron-range-bus-')
  const media = mediaCommand({ cwd: root })
  const ids = ['before.wav', 'during.wav', 'after.wav']
  const open: OpenProject = {
    entry: { id: 'p', name: 'p', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: 'p', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [],
      assets: ids.map(path => ({ id: path, path, name: path, kind: 'audio', tags: [], folder: '', updatedAt: 1 })),
      sequences: [{ id: 's', name: '短片', width: 64, height: 48, fps: 10, fpsDen: 1, sampleRate: 48000, updatedAt: 1,
        bus: { limit: 0.2, normalize: true }, tracks: [{ id: 'a', name: '', kind: 'audio', start: 0, duration: 12,
          clips: ids.map((assetId, i) => ({ id: assetId, assetId, start: i * 4, duration: 4, offset: 0, volume: i === 1 ? 0.2 : 4 })) }] }] }
  }
  await media('-f', 'lavfi', '-i', 'sine=f=440:r=48000:d=0.4', ids[0])
  for (const name of ids.slice(1)) await copyFile(join(root, ids[0]), join(root, name))
  const range = { start: 4, end: 8 }
  const play = async () => (await renderPlayback(open, 's', undefined, range)).file
  const first = await play()
  for (const i of [0, 2]) {
    const clip = open.project.sequences[0].tracks[0].clips[i]
    clip.volume = 1
    expect(await play()).not.toBe(first)
    clip.volume = 4
  }
  await renderSequence(open, 's', 'full.wav', { codec: 'wav' })
  const queued = planExport(open, 's', { codec: 'wav', ...range })
  expect(queued.sources).toEqual(ids.map(name => join(root, name)))
  queued.sources[1] = queued.sources[0]
  await rm(join(root, ids[1]))
  open.project.sequences.length = 0
  await queued.run('slice.wav')
  const pcm = (file: string) => media('-i', file, '-f', 's24le', '-')
  const bytes = 48000 / 10 * 2 * 3
  expect((await pcm('slice.wav')).equals((await pcm('full.wav')).subarray(range.start * bytes, range.end * bytes))).toBe(true)
})

it.runIf(hasMediaTools)('预渲染区间音画从零起算，重开按内容复用，替换原件后失效', async () => {
  const root = await mediaRoot('oneiron-playback-cache-')
  const media = mediaCommand({ cwd: root })
  const path = 'sample.mkv'
  const source = (color: string) => media('-y', '-f', 'lavfi', '-i',
    `color=red:s=64x48:r=10:d=1,drawbox=w=iw:h=ih:c=${color}:t=fill:enable='gte(n,4)'`,
    '-f', 'lavfi', '-i', 'sine=f=440:r=48000:d=1', '-c:v', 'ffv1', '-c:a', 'pcm_s16le', path)
  await source('blue')
  const span = { start: 0, duration: 10 }
  const open: OpenProject = {
    entry: { id: 'p', name: 'p', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: 'p', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [],
      assets: [{ id: path, path, name: path, kind: 'video', audioStreams: 1, tags: [], folder: '', updatedAt: 1 }],
      sequences: [{ id: 's', name: '短片', width: 64, height: 48, fps: 10, fpsDen: 1, sampleRate: 48000, updatedAt: 1,
        tracks: (['video', 'audio'] as const).map(kind => ({ id: kind, name: kind, kind, ...span,
          clips: [{ id: kind, assetId: path, offset: 0, ...span }] })) }] }
  }
  const range = { start: 3, end: 6 }
  const progress = vi.fn()
  const first = await renderPlayback(open, 's', progress, range)
  expect(progress).toHaveBeenLastCalledWith(3, 3)
  expect(first.hasAudio).toBe(true)
  const streams = JSON.parse((await exec(ffprobe, ['-v', 'error', '-show_streams', '-of', 'json', first.file])).stdout).streams
  expect(streams).toMatchObject([{ start_time: '0.000000', nb_frames: '3' }, { start_time: '0.000000' }])
  const pixels = await media('-i', first.file, '-an', '-pix_fmt', 'rgb24', '-f', 'rawvideo', '-')
  expect(pixels[0]).toBeGreaterThan(200)
  expect(pixels[64 * 48 * 3 + 2]).toBeGreaterThan(200)

  const reopened = structuredClone(open)
  reopened.project.revision++
  const cut = reopened.project.sequences[0]
  cut.captions = [{ id: 'later', start: 6, duration: 2, text: 'later' }]
  const play = () => renderPlayback(reopened, 's', progress, range)
  progress.mockClear()
  expect(await play()).toEqual(first)
  expect(progress).not.toHaveBeenCalled()
  cut.tracks[0].clips[0].opacity = 0.5
  expect((await play()).file).not.toBe(first.file)
  delete cut.tracks[0].clips[0].opacity
  expect(await play()).toEqual(first)
  await source('lime')
  expect((await play()).file).not.toBe(first.file)
  await rm(join(root, path))
  await expect(play()).rejects.toMatchObject({ code: 'ENOENT' })
})
