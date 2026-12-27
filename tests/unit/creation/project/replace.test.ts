import { existsSync } from 'node:fs'
import { mkdtemp, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { importAssets } from '../../../../src/main/creation/assets'
import { CreationProjects } from '../../../../src/main/creation/projects'
import { deleteHistory } from '../../../../src/main/creation/workspace/generation'

vi.mock('../../../../src/main/creation/media', () => ({
  mediaExtension: (path: string) => /\.(png|wav)$/.test(path),
  async describeMedia(root: string, path: string) {
    return path.endsWith('.wav') ? { kind: 'audio' } : { kind: 'image', width: (await readFile(join(root, path))).length }
  }
}))

let root: string
beforeEach(async () => { root = await mkdtemp(join(tmpdir(), 'oneiron-replace-')) })
afterEach(async () => { await rm(root, { recursive: true, force: true }) })
const guard = () => {}

async function setup(moveImport = false) {
  const projects = new CreationProjects(root)
  const { entry, project } = await projects.create(root, '画册')
  const source = join(root, '旧.png'), path = join(root, '新.png')
  await writeFile(source, 'old')
  await writeFile(path, 'replacement')
  const open = await projects.edit(entry.id, project.revision, 'window', async draft => {
    const [asset] = await importAssets({ entry, project: draft }, [source], moveImport ? undefined : 'image')
    if (moveImport) asset.folderId = 'image'
    Object.assign(asset, { tags: ['夜'], links: ['folder:'], jobId: 'result' })
    draft.jobs.push({ id: 'result', status: 'done', createdAt: 1, outputId: asset.id,
      input: { kind: 'image', provider: 'local', prompt: '夜', assetIds: [] } })
  })
  const original = open.project.assets[0]
  return { projects, open, original, args: { id: original.id, path }, file: (path: string) => join(dirname(entry.file), path) }
}

it('替换生成原件保留身份和引用，重启后可撤销和重做', async () => {
  const { projects, open, original, args, file } = await setup()
  const { project } = await projects.replaceMedia(open, args, 'window', guard)
  const [asset, take] = project.assets
  expect(project.assets).toHaveLength(2)
  expect(asset).toMatchObject({ id: original.id, tags: ['夜'], links: ['folder:'], folderId: 'image', width: 11 })
  expect(asset.jobId).toBeUndefined()
  expect(asset.previewKey).not.toBe(original.previewKey)
  expect(take.id).not.toBe(asset.id)
  expect(take.jobId).toBe('result')
  expect(project.jobs[0].outputId).toBe(take.id)
  expect(await readFile(file(take.path), 'utf8')).toBe('old')
  await expect(readFile(file(original.path))).rejects.toMatchObject({ code: 'ENOENT' })
  await writeFile(args.path, 'changed')
  const reopened = new CreationProjects(root)
  const undo = await reopened.undo(project.id, project.revision)
  expect(undo.project.assets).toEqual([original])
  expect(await readFile(file(original.path), 'utf8')).toBe('old')
  await expect(readFile(file(asset.path))).rejects.toMatchObject({ code: 'ENOENT' })
  const redo = await reopened.redo(project.id, undo.project.revision)
  expect(redo.project.assets).toEqual([asset, take])
  expect(redo.project.jobs).toEqual(project.jobs)
  expect(await readFile(file(take.path), 'utf8')).toBe('old')
  expect(await readFile(file(asset.path), 'utf8')).toBe('replacement')
  expect(await readFile(args.path, 'utf8')).toBe('changed')
})

it('保留已有任务使用的旧原件，类型错误或发布失败时清理新文件', async () => {
  const { projects, open, original, args, file } = await setup()
  const directory = dirname(file(original.path))
  const path = join(root, '声音.wav')
  await writeFile(path, 'audio')
  await expect(projects.replaceMedia(open, { ...args, path }, 'window', guard)).rejects.toThrow('类型')
  await expect(projects.replaceMedia(open, args, 'window', () => {
    if (!existsSync(file(original.path))) throw new Error('中止发布')
  })).rejects.toThrow('JSON publication retired')
  expect(await readdir(directory)).toEqual([original.name])
  const snapshot = await projects.edit(open.entry.id, open.project.revision, 'window', draft => {
    draft.jobs.push({ id: 'ref', status: 'draft', createdAt: 2, references: [original],
      input: { kind: 'image', provider: 'local', prompt: '夜', assetIds: [args.id] } })
  })
  const changed = await projects.replaceMedia(snapshot, args, 'window', guard)
  expect(changed.project.jobs[1]).toEqual(snapshot.project.jobs[1])
  expect(await readFile(file(original.path), 'utf8')).toBe('old')
  const undo = await projects.undo(open.entry.id, changed.project.revision)
  expect(undo.project.assets).toEqual([original])
})

it.each([false, true])('撤销新增素材时保留后来任务的冻结输入，扫描和重做沿原路径（同次移动：%s）', async moved => {
  const { projects, open, original, file } = await setup(moved)
  open.project.jobs.push({ id: 'pinned', status: 'draft', createdAt: 2, references: [original],
    input: { kind: 'image', provider: 'local', prompt: '夜', assetIds: [original.id] } })
  const saved = await projects.checkpoint(open)
  const undo = await projects.undo(open.entry.id, saved.project.revision)
  expect(undo.project.assets).toEqual([])
  expect(await readFile(file(undo.project.jobs[0].references![0].path), 'utf8')).toBe('old')
  const scan = await projects.syncDisk(undo, guard)
  expect(scan.open.project.assets).toEqual([])
  const redo = await projects.redo(open.entry.id, scan.open.project.revision)
  expect(redo.project.assets).toEqual([original])
  expect(await readFile(file(original.path), 'utf8')).toBe('old')
})

it('旧工程原件偏离逻辑目录时替换可反复撤销重做，删除节点结果保留新原件', async () => {
  const { projects, open, original, args, file } = await setup()
  await rename(file(original.path), file('assets/旧.png'))
  original.path = 'assets/旧.png'
  Object.assign(open.project.jobs[0], { nodeId: 'n', outputIds: [original.id, 'other'] })
  open.project.nodes = [{ id: 'n', x: 0, y: 0, assetId: original.id, kind: 'image', prompt: '', inputs: [], settings: { provider: 'local' } }]
  await writeFile(open.entry.file, JSON.stringify(open.project))
  let changed = await projects.replaceMedia(open, args, 'window', guard)
  const [asset, take] = changed.project.assets
  for (let i = 0; i < 2; i++) {
    const undo = await projects.undo(open.entry.id, changed.project.revision)
    expect(undo.project.assets).toEqual([original])
    expect(await readFile(file(original.path), 'utf8')).toBe('old')
    changed = await projects.redo(open.entry.id, undo.project.revision)
    expect(changed.project.jobs[0].outputIds).toEqual([take.id, 'other'])
    expect(changed.project.jobs[0].outputId).toBe(take.id)
  }
  const scanned = await projects.syncDisk(changed, guard)
  expect(scanned.open.project.assets).toEqual([asset, take])
  await deleteHistory(scanned.open, { id: 'result' })
  expect(scanned.open.project.assets).toEqual([asset])
  expect(scanned.open.project.nodes?.[0].assetId).toBe(original.id)
  expect(await readFile(file(asset.path), 'utf8')).toBe('replacement')
  expect(existsSync(file(take.path))).toBe(false)
})
