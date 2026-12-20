import { mkdir, readFile, readdir, rename, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { builtinTypes } from '../../../../src/main/creation/entities'
import { entityFiles, importEntity, publishEntityFiles, readEntityFile, remapEntity } from '../../../../src/main/creation/entity-files'
import type { CreationProject } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

function project(...names: string[]): CreationProject {
  return {
    version: 1, id: 'project', name: '短片', revision: 1, updatedAt: 1, types: builtinTypes(), entityFolders: true,
    assets: [], sequences: [], jobs: [], entities: names.map((name, i) => ({
      id: String(i), name, typeId: 'character', updatedAt: 1, description: '原稿', assetIds: [], values: { 年龄: 20 },
      variants: [{ id: 'winter', name: '冬装', values: { 服装: '大衣' } }]
    }))
  }
}

const done = async () => {}
const path = (name: string) => `assets/实体/角色/${name}/entity.json`

it('软件保存、改名及删除遇到尚未同步的外部修改时保留两边原稿，目标同名也保留', async () => {
  const root = await mediaRoot('oneiron-entity-conflict-')
  const before = project('林'), next = project('林'), renamed = project('夏')
  const file = join(root, path('林')), destination = join(root, path('夏'))
  await publishEntityFiles(root, undefined, before, done)
  const data = (await readEntityFile(file))!
  next.entities[0].description = '软件修改'
  const external = JSON.stringify({ ...data, entity: { ...data.entity, description: '外部修改' } })
  await writeFile(file, external)
  const publish = vi.fn(done)
  for (const draft of [next, renamed, project(), undefined]) {
    await expect(publishEntityFiles(root, before, draft, publish)).rejects.toThrow(/外部.*entity\.json/)
    expect(await readFile(file, 'utf8')).toBe(external)
    expect(await readEntityFile(destination)).toBeUndefined()
  }
  await rename(file, join(root, '移出的原稿.json'))
  await expect(publishEntityFiles(root, before, renamed, publish)).rejects.toThrow('冲突')
  expect(await readEntityFile(destination)).toBeUndefined()
  await writeFile(file, JSON.stringify(data))
  await mkdir(dirname(destination))
  await writeFile(destination, external)
  await expect(publishEntityFiles(root, before, renamed, publish)).rejects.toThrow('外部')
  expect(await readEntityFile(file)).toEqual(data)
  expect(await readFile(destination, 'utf8')).toBe(external)
  expect(publish).not.toHaveBeenCalled()
  expect(before.entities[0].description).toBe('原稿')
})

it('跨工程导入用本次扫描的副本重映射原件，扫描后的新编辑留到下次刷新', async () => {
  const root = await mediaRoot('oneiron-entity-import-')
  const source = project('夏'), before = project('林')
  const key = path('夏'), file = join(root, key)
  source.entities[0].assetIds = ['original']
  source.assets.push({ id: 'original', name: '夏.png', kind: 'image', path: 'assets/实体/角色/夏/基础设定/夏.png',
    updatedAt: 1, folder: '', tags: ['蓝'] })
  await publishEntityFiles(root, undefined, source, done)
  const incoming = (await readEntityFile(file))!
  const draft = structuredClone(before)
  draft.assets.push({ ...source.assets[0], id: 'local', tags: [] })
  const copy = importEntity(draft, incoming, key)
  remapEntity(draft, copy, incoming, 'assets/实体/角色/夏')
  const observed = new Map([[key, incoming]])
  const updated = structuredClone(incoming)
  updated.entity.description = '新编辑'
  await writeFile(file, JSON.stringify(updated))
  const publish = vi.fn(done)
  await expect(publishEntityFiles(root, before, draft, publish, false, observed)).rejects.toThrow('外部')
  expect(publish).not.toHaveBeenCalled()
  expect(await readEntityFile(file)).toEqual(updated)
  observed.set(key, updated)
  copy.description = updated.entity.description
  await publishEntityFiles(root, before, draft, publish, false, observed)
  expect(await readEntityFile(file)).toMatchObject({ entity: { description: '新编辑', assetIds: ['local'] },
    media: [{ id: 'local', tags: ['蓝'] }] })
  expect(copy.id).not.toBe(source.entities[0].id)
  expect(publish).toHaveBeenCalledOnce()
})

it('补齐旧工程时跳过坏文件，明确提示路径，手工修复后可继续改名', async () => {
  const root = await mediaRoot('oneiron-entity-repair-')
  const before = project('林', '夏'), next = project('秋', '夏')
  const file = join(root, path('林'))
  await mkdir(dirname(file), { recursive: true })
  const data = entityFiles(before).get(path('林'))!
  const publish = vi.fn(done)
  for (const broken of ['{', '{}', JSON.stringify({ ...data, media: [{}] }),
    JSON.stringify({ ...data, entity: { ...data.entity, variants: [null] } })]) {
    await writeFile(file, broken)
    await expect(readEntityFile(file)).rejects.toThrow(/格式.*entity\.json.*修复/)
    await publishEntityFiles(root, undefined, before, done, true)
    await expect(publishEntityFiles(root, before, next, publish)).rejects.toThrow('修复')
    expect(await readFile(file, 'utf8')).toBe(broken)
  }
  expect(publish).not.toHaveBeenCalled()
  expect((await readEntityFile(join(root, path('夏'))))?.entity.name).toBe('夏')
  await writeFile(file, JSON.stringify(data))
  await publishEntityFiles(root, before, next, publish)
  expect(await readEntityFile(file)).toBeUndefined()
  expect((await readEntityFile(join(root, path('秋'))))?.entity.name).toBe('秋')
  expect(publish).toHaveBeenCalledOnce()
})

it('工程发布失败时只回滚本次写入，保留回滚前的新修改', async () => {
  const root = await mediaRoot('oneiron-entity-rollback-')
  const before = project('林', '夏'), next = project('林', '秋')
  next.entities[0].description = '待保存'
  const file = join(root, path('林'))
  await publishEntityFiles(root, undefined, before, done)
  await expect(publishEntityFiles(root, before, next, async () => {
    await writeFile(file, '编辑器正在保存')
    throw new Error('工程写入失败')
  })).rejects.toThrow('工程写入失败')
  expect(await readFile(file, 'utf8')).toBe('编辑器正在保存')
  expect(await readdir(dirname(file))).toEqual(['entity.json'])
  expect((await readEntityFile(join(root, path('夏'))))?.entity.name).toBe('夏')
  expect(await readEntityFile(join(root, path('秋')))).toBeUndefined()
})
