import { mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { batchRename } from '../../../../src/main/creation/assets/batch-rename'
import { CreationProjects } from '../../../../src/main/creation/projects'
import type { Asset } from '../../../../src/shared/creation'

let root: string
beforeEach(async () => { root = await mkdtemp(join(tmpdir(), 'oneiron-batch-rename-')) })
afterEach(async () => { await rm(root, { recursive: true, force: true }) })

async function fixture() {
  const projects = new CreationProjects(join(root, 'profile'))
  const { entry, project } = await projects.create(root, '工程')
  const dir = join(dirname(entry.file), 'assets')
  const assets = ['a', 'b'].map((id): Asset => ({ id, name: `${id}.png`, kind: 'image', path: `assets/${id}.png`,
    thumbnail: `assets/${id}.png`, tags: [], folder: '', updatedAt: 1 }))
  for (const asset of assets) await writeFile(join(dir, asset.name), asset.id)
  const initial = await projects.edit(entry.id, project.revision, 'window', draft => {
    draft.assets.push(...assets, { ...assets[0], id: 'alias' })
    draft.jobs.push({ id: 'job', status: 'draft', createdAt: 1, references: structuredClone(assets),
      input: { kind: 'image', provider: 'local', prompt: '', assetIds: ['a', 'b'] } })
  })
  const rename = (a: string, b: string) => projects.edit(entry.id, initial.project.revision, 'window', (draft, moves) =>
    batchRename(draft, { names: [{ id: 'a', name: a }, { id: 'b', name: b }] }, moves))
  const bytes = () => Promise.all(['a.png', 'b.png'].map(name => readFile(join(dir, name), 'utf8')))
  return { projects, entry, dir, rename, bytes }
}

it('交换原件名，任务和共享路径只更新一次，整批撤销和重做', async () => {
  const { projects, entry, rename, bytes } = await fixture()
  const { project } = await rename('b', 'a.png')
  expect(project.assets.map(a => a.name)).toEqual(['b.png', 'a.png', 'b.png'])
  expect(project.jobs[0].references?.map(a => a.thumbnail)).toEqual(['assets/b.png', 'assets/a.png'])
  expect(await bytes()).toEqual(['b', 'a'])
  const undone = await projects.undo(entry.id, project.revision)
  expect(await bytes()).toEqual(['a', 'b'])
  expect(undone.project.jobs[0].references?.map(a => a.path)).toEqual(['assets/a.png', 'assets/b.png'])
  const redone = await projects.redo(entry.id, undone.project.revision)
  expect(redone.project.jobs).toEqual(project.jobs)
  expect(await bytes()).toEqual(['b', 'a'])
})

it('交换后跨任务 checkpoint 撤销和重做，按素材身份同步引用并保留最新提交', async () => {
  const { projects, entry, rename, bytes } = await fixture()
  const swapped = await rename('b', 'a')
  const job = swapped.project.jobs[0]
  job.status = 'submitted'
  job.remote = { taskId: 'remote' }
  job.input = { ...job.input, prompt: '已提交', assetIds: ['b', 'alias', 'a'] }
  const [a, b, alias] = swapped.project.assets
  job.references = structuredClone([b, alias, a])
  const submitted = await projects.checkpoint(swapped)
  const undone = await projects.undo(entry.id, submitted.project.revision)
  expect(undone.project.jobs[0]).toEqual({ ...job, references: [b, alias, a].map((ref, i) => {
    const name = i === 0 ? 'b.png' : 'a.png'
    return { ...ref, name, path: `assets/${name}`, thumbnail: `assets/${name}` }
  }) })
  expect(await bytes()).toEqual(['a', 'b'])

  undone.project.jobs[0].status = 'done'
  const done = await projects.checkpoint(undone)
  const redone = await projects.redo(entry.id, done.project.revision)
  expect(redone.project.jobs[0]).toEqual({ ...job, status: 'done' })
  expect(await bytes()).toEqual(['b', 'a'])
})

it('批内重名或磁盘已有目标保留全部原件和未登记文件', async () => {
  const { dir, rename, bytes } = await fixture()
  await expect(rename('新', '新.png')).rejects.toThrow('同名')
  await writeFile(join(dir, '外部.png'), 'original')
  const before = await readdir(dir)
  await expect(rename('b.png', '外部')).rejects.toThrow('同名')
  expect(await bytes()).toEqual(['a', 'b'])
  expect(await readFile(join(dir, '外部.png'), 'utf8')).toBe('original')
  expect((await readdir(dir)).sort()).toEqual(before.sort())
})
