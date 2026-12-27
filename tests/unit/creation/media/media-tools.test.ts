import { existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import { expect, it } from 'vitest'
import { importAssets } from '../../../../src/main/creation/assets'
import { mediaTools } from '../../../../src/main/creation/media-tools'
import type { OpenProject } from '../../../../src/shared/creation'
import { hasMediaTools, media, mediaRoot } from '../fixtures'

it.runIf(hasMediaTools)('媒体查询只读，视频采样、转图、混排和提取音频各新增一份原件', async () => {
  const root = await mediaRoot('oneiron-media-tools-')
  const open: OpenProject = {
    entry: { id: 'p', name: '媒体', file: join(root, '媒体.oneiron'), openedAt: 1 },
    project: { version: 1, id: 'p', name: '媒体', revision: 1, updatedAt: 1,
      assets: [], types: [], entities: [], sequences: [], jobs: [] }
  }
  const file = join(root, '原件.mp4')
  await media('-f', 'lavfi', '-i', 'color=red:s=64x32:d=1:r=10', '-f', 'lavfi', '-i', 'anullsrc=d=1', file)
  const [source] = await importAssets(open, [file])
  const before = structuredClone(open.project)
  const call = (op: string, args = {}) => mediaTools(open, `assets.${op}`, { assetId: source.id, ...args }, () => {})
  expect(await call('metadata')).toMatchObject({ assets: [{ assetId: source.id, streams: [
    { codec_type: 'video', width: 64 }, { codec_type: 'audio' }
  ] }] })
  expect(open.project).toEqual(before)
  const size = { columns: 2, tileWidth: 64, tileHeight: 32 }
  expect(await call('contactSheet', { ...size, frames: 3 })).toMatchObject({ asset: { width: 128, height: 64 } })
  expect(await call('convert', { format: 'png', width: 32, name: '首帧.png', folderId: 'image' }))
    .toMatchObject({ asset: { name: '首帧.png', width: 32, height: 16, folderId: 'image' } })
  const image = open.project.assets[2]
  expect(await call('contactSheet', { ...size, assetIds: [source.id, image.id] }))
    .toMatchObject({ asset: { width: 128, height: 32 } })
  expect(await call('extractAudio')).toMatchObject({ asset: { kind: 'audio', audioStreams: 1 } })
  const audio = open.project.assets[4]
  await media('-i', join(dirname(open.entry.file), audio.path), '-f', 'null', '-')
  await expect(call('extractAudio', { assetId: image.id })).rejects.toThrow('有声视频')
  expect(open.project.assets).toHaveLength(5)
}, 20000)

it.runIf(hasMediaTools)('媒体复制后提交失败只回滚本次副本，重试沿用原名称', async () => {
  const root = await mediaRoot('oneiron-media-rollback-')
  const file = join(root, '原件.wav')
  await media('-f', 'lavfi', '-i', 'anullsrc=d=0.1', file)
  const workspace = new CreationWorkspace(join(root, 'profile'))
  const run = (op: string, args: Record<string, unknown>, guard = () => {}) =>
    workspace.run({ op, args }, guard) as Promise<OpenProject>
  const { project } = await run('create', { directory: root, name: '媒体' })
  const projectId = project.id
  const open = await run('assets.import', { projectId, revision: project.revision, paths: [file] })
  const [source] = open.project.assets
  const base = dirname(open.entry.file)
  const output = join(base, dirname(source.path), '原件 (2).wav')
  const args = { projectId, revision: open.project.revision, assetId: source.id, name: source.name, format: 'wav' }
  await expect(run('assets.convert', args, () => {
    if (existsSync(output)) throw new Error('中断工程发布')
  })).rejects.toThrow('JSON publication retired before commit')
  expect(existsSync(output)).toBe(false)
  expect(existsSync(join(base, source.path))).toBe(true)
  const saved = await run('assets.convert', args)
  expect(saved.project.assets.at(-1)?.name).toBe('原件 (2).wav')
  expect(existsSync(output)).toBe(true)
})
