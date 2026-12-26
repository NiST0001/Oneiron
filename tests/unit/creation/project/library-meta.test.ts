import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { packProject, unpackProject } from '../../../../src/main/creation/archive'
import { transferAssets } from '../../../../src/main/creation/assets/transfer'
import { organizeAssets } from '../../../../src/main/creation/library-meta'
import { CreationProjects } from '../../../../src/main/creation/projects'
import { PACKAGE_EXT, type Asset } from '../../../../src/shared/creation'

let root: string
beforeEach(async () => { root = await mkdtemp(join(tmpdir(), 'oneiron-library-')) })
afterEach(async () => { await rm(root, { recursive: true, force: true }) })

async function fixture() {
  const projects = new CreationProjects(join(root, 'profile'))
  const { entry, project } = await projects.create(root, '源')
  const assets = ['a', 'b', 'c'].map((id): Asset => ({ id, name: `${id}.png`, kind: 'image',
    path: `assets/${id}.png`, tags: [], folder: '', updatedAt: 1 }))
  for (const asset of assets) await writeFile(join(dirname(entry.file), asset.path), asset.id)
  const source = await projects.edit(entry.id, project.revision, 'window', draft => {
    draft.assets.push(...assets)
    draft.sequences.push({ id: 'seq', name: '片', width: 1280, height: 720, fps: 24, fpsDen: 1,
      sampleRate: 48000, tracks: [], updatedAt: 1 })
    organizeAssets(draft, { ids: ['a', 'c'], rating: 5 })
    organizeAssets(draft, { ids: ['b', 'a', 'c'], groupName: '修订', coverId: 'c' })
    organizeAssets(draft, { folderId: 'image', coverId: 'c' })
    organizeAssets(draft, { folderId: 'video:seq', coverId: 'a' })
    organizeAssets(draft, { folderId: 'canvas:default', coverId: 'b' })
  })
  return { projects, source }
}

it('工程包往返保留评分、文件夹封面和版本组身份及顺序', async () => {
  const { projects, source } = await fixture()
  const file = join(root, `工程${PACKAGE_EXT}`)
  await packProject(source, file)
  const restored = await projects.register(await unpackProject(file, root))
  expect(restored.project.library).toEqual(source.project.library)
})

it('跨工程只带随行成员，按原顺序补代表，重新绑定视频封面并保留目标封面', async () => {
  const { projects, source } = await fixture()
  const target = await projects.create(root, '目标')
  const copy = (assetIds: string[]) => transferAssets(source, target, { assetIds, sequenceIds: ['seq'] })
  await copy(['a', 'b'])
  const [a, b] = target.project.assets
  const library = target.project.library!
  expect(library.ratings).toEqual({ [a.id]: 5 })
  expect(library.covers).toEqual({ [`video:${target.project.sequences[0].id}`]: a.id })
  expect(Object.values(library.groups)).toEqual([{ name: '修订', ids: [b.id, a.id], coverId: b.id }])
  expect(Object.keys(library.groups)).not.toEqual(Object.keys(source.project.library!.groups))
  organizeAssets(target.project, { folderId: 'image', coverId: a.id })
  await copy(['c'])
  expect(library.covers.image).toBe(a.id)
  expect(Object.keys(library.groups)).toHaveLength(1)
  expect(library.ratings[target.project.assets[2].id]).toBe(5)
})

it('评分清除、代表切换、撤销和重做沿同一工程历史，失效成员随提交清理', async () => {
  const { projects, source: { entry, project } } = await fixture()
  const [groupId] = Object.keys(project.library!.groups)
  const changed = await projects.edit(entry.id, project.revision, 'window', draft => {
    organizeAssets(draft, { ids: ['a'], rating: 0 })
    organizeAssets(draft, { groupId, coverId: 'a' })
    organizeAssets(draft, { folderId: 'image' })
  })
  expect(changed.project.library!.ratings).toEqual({ c: 5 })
  expect(changed.project.library!.groups[groupId].coverId).toBe('a')
  expect(changed.project.library!.covers.image).toBeUndefined()
  const previous = await projects.undo(entry.id, changed.project.revision)
  expect(previous.project.library).toEqual(project.library)
  const restored = await projects.redo(entry.id, previous.project.revision)
  expect(restored.project.library).toEqual(changed.project.library)
  const reduced = await projects.edit(entry.id, restored.project.revision, 'window', draft => {
    draft.assets = draft.assets.filter(asset => asset.id === 'b')
  })
  expect(reduced.project.library).toEqual({ ratings: {}, covers: { 'canvas:default': 'b' }, groups: {} })
})
