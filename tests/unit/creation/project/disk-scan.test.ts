import { mkdir, mkdtemp, rename, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { scan } from '../../../../src/main/creation/disk-scan'

async function project(...dirs: string[]) {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-disk-scan-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  for (const path of dirs) await mkdir(join(root, path), { recursive: true })
  return root
}

it('增量扫描复用同目录和其他分支的原件，补读发布索引以外的实体文件', async () => {
  const images = 'assets/图像/素材', actor = 'assets/实体/角色/夏'
  const root = await project(images, actor + '/基础设定')
  const image = images + '/风.png', other = images + '/云.png'
  const sidecar = actor + '/entity.json', cover = actor + '/基础设定/夏.png'
  for (const path of [image, other, sidecar, cover]) await writeFile(join(root, path), 'a')
  const { index } = await scan(root, {})
  delete index[sidecar]
  await writeFile(join(root, image), 'changed')
  const next = await scan(root, index, new Set([image]))
  expect(next.index[image].content).not.toBe(index[image].content)
  for (const path of [other, cover]) expect(next.index[path]).toBe(index[path])
  expect(next.files.has(sidecar)).toBe(true)
  expect(index[sidecar]).toBeUndefined()
  expect(next).toEqual(await scan(root, {}))
})

it('目录跨层移动、单边改名和递归删除后与全量扫描一致，父目录先于子目录', async () => {
  const old = 'assets/原画', moved = 'assets/短片/美术', renamed = 'assets/短片/新美术'
  const root = await project(old + '/深处', 'assets/短片', 'assets/原画集')
  const file = '/深处/风.png'
  await writeFile(join(root, old + file), 'a')
  const before = await scan(root, {})
  await rename(join(root, old), join(root, moved))
  const after = await scan(root, before.index, new Set([moved + file, moved]))
  expect(after.index[moved + file].key).toBe(before.index[old + file].key)
  expect([...after.dirs].indexOf(moved)).toBeLessThan([...after.dirs].indexOf(moved + '/深处'))
  expect(after).toEqual(await scan(root, {}))
  await rename(join(root, moved), join(root, renamed))
  const next = await scan(root, after.index, new Set([moved]))
  expect(next).toEqual(await scan(root, {}))
  await rm(join(root, renamed), { recursive: true })
  expect(await scan(root, next.index, new Set([renamed + file]))).toEqual(await scan(root, {}))
})

it('只收到最后一个文件的通知也收齐整棵新实体目录', async () => {
  const type = 'assets/实体/角色', actor = type + '/秋'
  const root = await project(type)
  const { index } = await scan(root, {})
  await mkdir(join(root, actor, '基础设定'), { recursive: true })
  const cover = actor + '/基础设定/封面.png'
  await writeFile(join(root, actor, 'entity.json'), '{}')
  await writeFile(join(root, cover), 'a')
  const next = await scan(root, index, new Set([cover]))
  expect(next.files).toEqual(new Set([actor + '/entity.json', cover]))
  expect(next).toEqual(await scan(root, {}))
})

it('撤销后保留的原件即使上级目录已退出登记仍在扫描结果中', async () => {
  const root = await project('assets/副本/分组')
  const path = 'assets/副本/分组/风.png'
  await writeFile(join(root, path), 'a')
  const before = await scan(root, {})
  const index = { assets: before.index.assets, [path]: before.index[path] }
  expect(await scan(root, index, new Set())).toEqual(before)
})

it.skipIf(process.platform === 'win32')('增量扫描跳过已替换为符号链接的上级目录', async () => {
  const root = await project('assets/原画/风景')
  const path = 'assets/原画/风景/风.png'
  await writeFile(join(root, path), 'a')
  const { index } = await scan(root, {})
  await rename(join(root, 'assets/原画'), join(root, '外部'))
  await symlink(join(root, '外部'), join(root, 'assets/原画'))
  const next = await scan(root, index, new Set([path]))
  expect(next.files.size).toBe(0)
  expect(next).toEqual(await scan(root, {}))
})
