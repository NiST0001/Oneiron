import { readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { expect, it } from 'vitest'
import { transferAssets } from '../../../../src/main/creation/assets/transfer'
import { projectCollect } from '../../../../src/main/creation/project-collect'
import { projectReport } from '../../../../src/main/creation/project-reports'
import { inspectEntities } from '../../../../src/main/creation/entity-tools'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import type { CreationActor, OpenProject } from '../../../../src/shared/creation'
import { makeStaticPng } from '../../../fixtures/static-png'
import { hasMediaTools, mediaRoot } from '../fixtures'

const actor: CreationActor = { kind: 'session', id: 'artist', name: '画师' }

async function fixture() {
  const directory = await mediaRoot('oneiron-entity-tools-')
  const workspace = new CreationWorkspace(join(directory, 'profile'))
  const guard = () => {}
  const open = await workspace.run({ op: 'create', args: { directory, name: '角色表' } }, guard) as OpenProject
  const projectId = open.project.id
  await workspace.run({ op: 'grants.set', args: { projectId, grants: [actor] } }, guard)
  const run = async (op: string, args: Record<string, unknown>, window = false) => {
    const { project } = await workspace.run({ op, args: { projectId, revision: open.project.revision, ...args } },
      guard, window ? undefined : actor) as OpenProject
    open.project = project
    return project
  }
  return { open, directory, run }
}

it('按名称移除实体自定义属性和全部变体值，保留其他属性并可撤销', async () => {
  const { run } = await fixture()
  const customFields = ['职业', '年龄', '阵营'].map(name => ({ name, kind: 'text' }))
  const saved = await run('entities.save', { entity: { id: 'a', name: '小雨', customFields,
    values: { 职业: '学生', 年龄: '18', 阵营: '南' }, variants: [
      { id: 'day', name: '白天', values: { 职业: '店员', 阵营: '北' } },
      { id: 'night', name: '夜晚', values: { 年龄: '19' } }
    ] } })
  const remove = (names: string[]) => run('entities.removeFields', { entityId: 'a', names })
  await expect(remove(['职业', '未知'])).rejects.toThrow('未知')
  const [entity] = (await remove(['职业', '年龄'])).entities
  expect(entity.customFields).toEqual([customFields[2]])
  expect(entity.values).toEqual({ 阵营: '南' })
  expect(entity.variants[0].values).toEqual({ 阵营: '北' })
  expect(entity.variants[1].values).not.toHaveProperty('年龄')
  expect((await remove(['阵营'])).entities[0].customFields).toBeUndefined()
  await run('undo', {})
  expect((await run('undo', {})).entities).toEqual(saved.entities)
})

it('只移除指定变体字段，保留其他变体及老工程继承值', async () => {
  const { run } = await fixture()
  const customFields = [{ name: '职业', kind: 'text' }]
  await run('entities.save', { entity: { id: 'a', name: '小雨', customFields, values: { 职业: '店员' },
    variants: [{ id: 'day', name: '白天', values: { 职业: '画家' } }, { id: 'night', name: '夜晚' }] } })
  const edit = async (variantId: string, restore = false) =>
    (await run('entities.removeFields', { entityId: 'a', names: ['职业'], variantId, restore })).entities[0]
  await expect(edit('unknown')).rejects.toThrow()
  const changed = await edit('day')
  expect(changed.customFields).toEqual(customFields)
  expect(changed.values).toEqual({ 职业: '店员' })
  expect(changed.variants[0]).toMatchObject({ excludedFields: ['职业'], values: {} })
  expect(changed.variants[1].excludedFields).toBeUndefined()
  const first = await edit('')
  expect(first.variants[1].values).toEqual({ 职业: '店员' })
  expect(first.variants[0].values).toEqual({})
  expect((await edit('day', true)).variants[0].excludedFields).toBeUndefined()
  expect((await run('undo', {})).entities[0]).toEqual(first)
})

it('实体关系按 ID 保存，改名、合并、删除与撤销同步两端', async () => {
  const { open, run } = await fixture()
  for (const id of ['a', 'b', 'c']) await run('entities.save', { entity: { id, name: id } })
  const relations = [{ entityId: 'b', label: '师父', note: '旧相识' }]
  await run('entities.save', { entity: { id: 'a', name: 'a', relations } })
  const renamed = await run('entities.save', { entity: { id: 'b', name: '老师', relations: [{ entityId: 'a', label: '学生' }] } })
  expect(renamed.entities[0].relations).toEqual(relations)
  await expect(projectReport(open, 'entities.relations', { entityId: 'b' })).resolves.toMatchObject({
    relations: [{ from: { entityId: 'a' }, ...relations[0] }, { from: { entityId: 'b' }, entityId: 'a' }]
  })
  await expect(projectCollect(open, 'project.validate', { entityId: 'a' }, () => {})).resolves.toMatchObject({ valid: true, counts: { entities: 2 } })
  const target = (await fixture()).open
  await transferAssets(open, target, { entityIds: ['a'] })
  const [a, b] = target.project.entities
  expect(a.id).not.toBe('a')
  expect(a.relations).toEqual([{ ...relations[0], entityId: b.id }])
  expect(b.relations?.[0].entityId).toBe(a.id)
  const merged = await run('entities.merge', { targetId: 'c', sourceIds: ['b'] })
  expect(merged.entities.map(e => e.relations)).toEqual([[{ ...relations[0], entityId: 'c' }], [{ entityId: 'a', label: '学生' }]])
  const removed = await run('entities.remove', { id: 'c' })
  expect(removed.entities[0].relations).toBeUndefined()
  expect((await run('undo', {})).entities[0].relations?.[0].entityId).toBe('c')
  expect((await run('entities.save', { entity: { id: 'a', name: 'a', relations: [] } })).entities[0].relations).toBeUndefined()
})

it('批量归类、编辑、合并变体和排序保留旧身份，检查覆盖重名、空参考和未使用实体', async () => {
  const { open, run } = await fixture()
  for (const id of ['a', 'b']) await run('entities.save', { entity: { id, name: '小雨', variantMode: 'only', variants: [
    { id: 'day', name: '白天', description: '雨衣' }, { id: 'night', name: '夜晚', description: '提灯' }
  ] } })
  const { folderLocations } = await run('assets.createFolder', { parent: 'entity:', name: '人物' }, true)
  const folderId = folderLocations![0].id
  const batch = await run('entities.batch', { ids: ['a', 'b'], folderId, addTags: ['角色', '主角'] })
  for (const entity of batch.entities) expect(entity).toMatchObject({ folderId, tags: ['角色', '主角'] })
  await run('entities.batch', { edits: [{ id: 'b', removeTags: ['主角'], patch: { links: ['image'] } }] })
  expect(open.project.entities[1]).toMatchObject({ tags: ['角色'], links: ['image'] })
  const merge = await run('entities.variants', { entityId: 'a', action: 'merge', variantIds: ['day', 'night'], name: '黄昏' })
  const merged = merge.entities[0].variants[2]
  expect(merged.description).toBe('雨衣\n提灯')
  const variantIds = [merged.id, 'night', 'day']
  await run('entities.variants', { entityId: 'a', action: 'reorder', variantIds })
  expect(open.project.entities[0].variants.map(v => v.id)).toEqual(variantIds)
  open.project.jobs.push({ id: 'job', status: 'done', createdAt: 1, input: {
    kind: 'image', provider: 'local', prompt: '', assetIds: [], entities: [{ entityId: 'a' }]
  } })
  const before = structuredClone(open.project)
  const report = await inspectEntities(open, {})
  expect(report).toMatchObject({ duplicates: [['a', 'b']], unused: ['b'] })
  expect(report.missing).toHaveLength(5)
  expect(open.project).toEqual(before)
})

it.runIf(hasMediaTools)('按图批量创建实体和复制变体采用独立原件，撤销保留来源', async () => {
  const { directory, run, open } = await fixture()
  const paths = ['阿青', '小白'].map(name => join(directory, `${name}.png`))
  await Promise.all(paths.map(path => writeFile(path, makeStaticPng(16, 16))))
  const imported = await run('assets.import', { paths }, true)
  const assetIds = imported.assets.map(asset => asset.id)
  const created = await run('entities.fromAssets', { typeId: 'character', assetIds })
  expect(created.entities).toHaveLength(2)
  const first = created.entities[0], source = first.variants[0]
  expect(first.tags).toContain('角色')
  expect(source.assetIds).toEqual([source.coverId])
  expect(assetIds).not.toContain(source.coverId)
  const copied = await run('entities.variants', { entityId: first.id, action: 'copy', variantId: source.id, name: '新装' })
  const copy = copied.entities[0].variants[1]
  expect(copy.coverId).not.toBe(source.coverId)
  const path = copied.assets.find(asset => asset.id === copy.coverId)!.path
  expect(await readFile(join(dirname(open.entry.file), path))).toEqual(await readFile(paths[0]))
  const undone = await run('undo', {}, true)
  expect(undone.entities[0].variants).toEqual([source])
  expect(undone.assets.map(a => a.id)).toEqual(created.assets.map(a => a.id))
})
