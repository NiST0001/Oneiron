import { readFile, rename, utimes, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import * as programs from '../../../../src/main/creation/programs'
import { findDuplicates } from '../../../../src/main/creation/duplicates'
import type { AssetKind, CreationProject } from '../../../../src/shared/creation'
import { hasFFmpeg, mediaRoot } from '../fixtures'

function mockFrames(frame: (input: string) => Buffer | Promise<Buffer>) {
  return vi.spyOn(programs, 'runMedia').mockImplementation(async (_tool, _cwd, args, _log, bytes) => {
    bytes?.(await frame(args[args.indexOf('-i') + 1]))
    return { durationMs: 1, cancelled: false, timedOut: false, exitCode: 0 }
  })
}

function library() {
  const project: CreationProject = {
    version: 1, id: 'test', name: 'test', revision: 1, updatedAt: 1,
    assets: [], types: [], entities: [], sequences: [], jobs: []
  }
  function add(id: string, path: string, kind: AssetKind) {
    project.assets.push({ id, name: id, kind, path, updatedAt: 1, tags: [], folder: '', links: ['image'] })
  }
  return { project, add }
}

it('按原件全文分组，保留多个素材身份，忽略链接和缺失文件', async () => {
  const root = await mediaRoot('oneiron-duplicates-')
  const { project, add } = library()
  const data = Buffer.alloc(5 * 1024 * 1024, 7)
  await writeFile(join(root, 'a'), data)
  await writeFile(join(root, 'b'), data)
  data[123456]++
  await writeFile(join(root, 'c'), data)
  add('video', 'a', 'video')
  add('sound', 'b', 'audio')
  add('other', 'c', 'video')
  add('missing', 'missing', 'audio')
  await writeFile(join(root, 'note'), '')
  add('note', 'note', 'text')
  add('shared', 'note', 'text')
  const entry = { id: 'test', name: 'test', file: join(root, 'test.oneironproj'), openedAt: 1 }
  expect(await findDuplicates({ entry, project })).toEqual({ exact: [['video', 'sound'], ['note', 'shared']], similar: [] })
  expect((await readFile(join(root, 'c'))).equals(data)).toBe(true)
})

it('相似检测按图片计漏检，精确分组独立，成功采样按文件身份、时间与大小复用', async () => {
  const root = await mediaRoot('oneiron-sample-cache-')
  const { project, add } = library()
  const a = join(root, 'a'), b = join(root, 'b')
  await writeFile(a, 'a')
  await writeFile(b, 'b')
  add('a', a, 'image')
  add('copy', a, 'image')
  add('b', b, 'image')
  const exact = [['a', 'copy']]
  const result = { durationMs: 1, cancelled: false, timedOut: false }
  const media = vi.spyOn(programs, 'runMedia').mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce({ ...result, exitCode: 1 })
    .mockImplementation(async (_tool, _cwd, _args, _log, bytes) => {
      bytes?.(Buffer.alloc(16 * 16 * 4, 255))
      return { ...result, exitCode: 0 }
    })
  try {
    expect(await findDuplicates(project)).toEqual({ exact, similar: [], skipped: 3 })
    expect(await findDuplicates(project)).toEqual({ exact, similar: [], skipped: 2 })
    expect(await findDuplicates(project)).toEqual({ exact, similar: [['a', 'copy', 'b']] })
    expect(media).toHaveBeenCalledTimes(4)
    const moved = join(root, 'moved')
    await rename(b, moved)
    project.assets[2].path = moved
    await findDuplicates(project)
    expect(media).toHaveBeenCalledTimes(4)
    await utimes(moved, 100, 100)
    await findDuplicates(project)
    await writeFile(moved, 'bb')
    await utimes(moved, 100, 100)
    await findDuplicates(project)
    expect(media).toHaveBeenCalledTimes(6)
  } finally { media.mockRestore() }
})

it('采样期间原路径被替换时计入跳过，恢复原图后重新采样', async () => {
  const root = await mediaRoot('oneiron-sample-replace-')
  const { project, add } = library()
  const a = join(root, 'a'), b = join(root, 'b'), saved = join(root, 'saved')
  await writeFile(a, 'a')
  await writeFile(b, 'b')
  add('a', a, 'image')
  add('b', b, 'image')
  let reads = 0
  const media = mockFrames(async input => {
    const replaced = input === `file:${a}` && ++reads === 1
    if (replaced) {
      await rename(a, saved)
      await writeFile(a, 'x')
    }
    return Buffer.alloc(16 * 16 * 4, replaced ? 0 : 255)
  })
  try {
    expect(await findDuplicates(project)).toEqual({ exact: [], similar: [], skipped: 1 })
    await rename(saved, a)
    expect(await findDuplicates(project)).toEqual({ exact: [], similar: [['a', 'b']] })
    expect(reads).toBe(2)
  } finally { media.mockRestore() }
})

it('RGBA 分区预筛保留恰好达标的图片，排除超出阈值和同亮度反向布局', async () => {
  const root = await mediaRoot('oneiron-sample-boundary-')
  const { project, add } = library()
  const frames = new Map<string, Buffer>()
  for (const id of ['base', 'edge', 'over', 'flip']) {
    const path = join(root, id)
    await writeFile(path, id)
    add(id, path, 'image')
    const pixels = Buffer.alloc(16 * 16 * 4, 255)
    const delta = id === 'edge' || id === 'over' ? 16 : 0
    for (let i = 0; i < 16 * 16; i++) {
      const gray = (i % 16 < 8) !== (id === 'flip') ? 0 : 128
      pixels.fill(gray + delta, i * 4, i * 4 + 3)
    }
    if (id === 'over') pixels[3]-- // 预乘后 RGB 保持 16，透明度让总平方误差多 1。
    frames.set(`file:${path}`, pixels)
  }
  const media = mockFrames(input => frames.get(input)!)
  try {
    expect(await findDuplicates(project)).toEqual({ exact: [], similar: [['base', 'edge']] })
  } finally { media.mockRestore() }
})

it.skipIf(!hasFFmpeg)('相似图包含缩放和轻微调色副本，区分布局与颜色，精确副本单独成组', async () => {
  const root = await mediaRoot('oneiron-similar-', 'ffmpeg')
  const { project, add } = library()
  async function image(id: string, size: number, tint: number, reverse = false) {
    const path = join(root, id + '.ppm')
    const rgb = Buffer.alloc(size * size * 3)
    for (let i = 0; i < size * size; i++) {
      rgb[i * 3] = (i % size < size / 2) !== reverse ? 200 : 20
      rgb[i * 3 + 1] = tint
    }
    await writeFile(path, Buffer.concat([Buffer.from(`P6\n${size} ${size}\n255\n`), rgb]))
    add(id, path, 'image')
  }
  await image('a', 32, 10)
  await image('b', 32, 10)
  await image('flip', 32, 10, true)
  await image('green', 32, 230)
  expect(await findDuplicates(project)).toEqual({ exact: [['a', 'b']], similar: [] })
  await image('small', 16, 14)
  expect(await findDuplicates(project)).toEqual({ exact: [['a', 'b']], similar: [['a', 'b', 'small']] })
})
