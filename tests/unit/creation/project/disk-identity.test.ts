import { copyFile, mkdir, mkdtemp, open, rename, rm, utimes, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { match, publishedIndex, sameContent, stable, stamp, type DiskIndex, type Stamp } from '../../../../src/main/creation/disk-identity'
import type { CreationProject } from '../../../../src/shared/creation'

let root: string
beforeEach(async () => { root = await mkdtemp(join(tmpdir(), 'oneiron-identity-')) })
afterEach(async () => { await rm(root, { recursive: true, force: true }) })

it('按已发布路径持久化指纹，复制改名后删源沿用身份，保留源时副本独立', async () => {
  const path = 'assets/原件.png', target = 'assets/副本.png'
  const project: CreationProject = {
    version: 1, id: 'test', name: '测试', revision: 1, updatedAt: 1,
    assets: [{ id: 'A', name: '原件.png', path, kind: 'image', updatedAt: 1, folder: '', tags: [] }],
    types: [], entities: [], sequences: [], jobs: []
  }
  await mkdir(join(root, 'assets'))
  await writeFile(join(root, path), 'same bytes')
  await copyFile(join(root, path), join(root, target))
  const previous: DiskIndex = JSON.parse(JSON.stringify(await publishedIndex(root, project, {})))
  expect(Object.keys(previous).sort()).toEqual(['assets', path])
  expect(await stamp(join(root, path), previous[path])).toBe(previous[path])
  const { key, content } = previous[path]
  expect(sameContent({ key, content }, previous[path])).toBe(true)
  const copy = (await stamp(join(root, target)))!
  expect(copy.key).not.toBe(previous[path].key)
  expect(match(previous, { ...previous, [target]: copy })(path)).toBe(path)
  await rm(join(root, path))
  expect(match(previous, { [target]: copy })(path)).toBe(target)
  expect(match(previous, { [target]: { ...copy, key: 'other-device:1:1' } })(path)).toBe(target)
})

it('同名覆盖优先保留目标身份，重复内容与硬链接歧义均跳过推断', async () => {
  const file = join(root, 'a.png')
  await writeFile(file, 'blue')
  await utimes(file, 1000, 1000)
  const a = (await stamp(file))!
  await rename(file, join(root, 'old.png'))
  await writeFile(file, 'pink')
  await utimes(file, 1000, 1000)
  const b = (await stamp(file, a))!
  expect(a.content).toBe(b.content)
  expect(sameContent(a, b)).toBe(false)
  const copy = { ...a, key: 'copy' }
  const replaced = match({ a, b }, { b: copy })
  expect(replaced('a')).toBeUndefined()
  expect(replaced('b')).toBe('b')
  expect(match({ a }, { a: b, c: copy })('a')).toBe('a')
  expect(match({ a }, { c: copy, d: { ...copy, key: 'd' } })('a')).toBeUndefined()
  expect(match({ a, b: { ...a, key: 'b' } }, { c: copy })('a')).toBeUndefined()
  expect(match({ a, b: a }, { b: a })('a')).toBeUndefined()
  const swap = match({ a, b }, { a: b, b: a })
  expect([swap('a'), swap('b')]).toEqual(['b', 'a'])
})

it('大文件的中段参与指纹，写入中和已消失的文件留待后续扫描', async () => {
  const path = join(root, '长片.mov')
  const handle = await open(path, 'w')
  const size = 64 * 1024 * 1024
  let first: Stamp
  try {
    await handle.truncate(size)
    first = (await stamp(path))!
    await handle.write(Buffer.from('frame'), 0, 5, size / 2)
  } finally { await handle.close() }
  const next = (await stamp(path, first))!
  expect(next.fingerprint).not.toBe(first.fingerprint)
  expect(await stable(path, first)).toBe(false)
  expect(await stable(path, next)).toBe(true)
  await rm(path)
  expect(await stable(path, next)).toBe(false)
})
