import { mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { applyAssetEdit } from '../../../../src/main/creation/assets'
import { CreationProjects } from '../../../../src/main/creation/projects'
import { applyTextEdit, readTextAsset, type TextSaved } from '../../../../src/main/creation/texts'
import type { OpenProject } from '../../../../src/shared/creation'

async function fixture(limit?: () => number) {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-text-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  const projects = new CreationProjects(join(root, 'profile'), limit)
  const open = await projects.create(join(root, 'work'), '写作')
  return { root, projects, open }
}

it('按工程轮换撤销前的文本和工程，重复保存复用版本，关闭后保留已有备份', async () => {
  let limit = 2
  const { projects, open, root } = await fixture(() => limit)
  const id = open.entry.id
  const dir = join(dirname(open.entry.file), 'project.oneironproj.backups')
  const created = await projects.edit(id, open.project.revision, 'window', async (project, _, texts) => {
    await applyTextEdit({ entry: open.entry, project }, 'text.create', { name: '剧本', content: '大纲' }, texts)
  })
  const asset = created.project.assets[0]
  const base = (await readTextAsset(created, asset.id)).hash
  const saved = await projects.edit(id, created.project.revision, 'window', async (project, _, texts) => {
    await applyTextEdit({ entry: open.entry, project }, 'text.save', { assetId: asset.id, base, content: '完整剧本' }, texts)
  })
  // The watcher must not issue a second revision and remount the text editor.
  const scan = await projects.syncDisk(saved, () => {})
  expect(scan.retry).toBe(false)
  expect(scan.open.project.revision).toBe(saved.project.revision)
  expect(scan.open.project.assets).toEqual(saved.project.assets)
  await projects.backup(saved)
  const undone = await projects.undo(id, saved.project.revision)
  const versions = (await readdir(dir)).sort()
  expect(versions).toHaveLength(2)
  for (const [i, view] of [created, saved].entries()) {
    const path = join(dir, versions[i])
    expect(JSON.parse(await readFile(join(path, 'project.oneironproj'), 'utf8'))).toEqual(view.project)
    expect(await readFile(join(path, asset.path), 'utf8')).toBe(['大纲', '完整剧本'][i])
  }
  await expect(readdir(join(root, 'profile', 'creation', 'backups'))).rejects.toMatchObject({ code: 'ENOENT' })
  const copy = await projects.copy(id, join(root, 'work'), '副本')
  await expect(readdir(copy.entry.file + '.backups')).rejects.toMatchObject({ code: 'ENOENT' })
  limit = 0
  await projects.redo(id, undone.project.revision)
  expect((await readdir(dir)).sort()).toEqual(versions)
})

it('新建、读写并保留文本编码与换行，撤销重做同时还原工程和文件', async () => {
  const { projects, open } = await fixture()
  let meta: TextSaved | undefined
  const created = await projects.edit(open.project.id, open.project.revision, 'window', async (project, _moves, texts) => {
    meta = await applyTextEdit({ entry: open.entry, project }, 'text.create', { name: '笔记', format: 'md' }, texts)
  })
  const asset = created.project.assets[0]
  expect(asset).toMatchObject({ kind: 'text', name: '笔记.md', path: 'assets/文本/素材/笔记.md', textFormat: 'markdown', folderId: 'text' })
  const file = join(dirname(created.entry.file), asset.path)
  expect(await readFile(file, 'utf8')).toBe('')
  expect(meta).toMatchObject({ assetId: asset.id, lineEnding: 'lf', bom: false })

  await writeFile(file, '\uFEFF# 标题\r\n\r\n正文\r\n')
  const before = await readTextAsset(created, asset.id)
  expect(before).toMatchObject({ bom: true, lineEnding: 'crlf', content: '# 标题\n\n正文\n', path: asset.path })
  const saved = await projects.edit(created.project.id, created.project.revision, 'window', async (project, _moves, texts) => {
    meta = await applyTextEdit({ entry: created.entry, project }, 'text.save', {
      assetId: asset.id, content: '# 标题\n\n新正文\n', base: before.hash,
    }, texts)
  })
  expect(await readFile(file, 'utf8')).toBe('\uFEFF# 标题\r\n\r\n新正文\r\n')
  expect(meta).toMatchObject({ assetId: asset.id, lineEnding: 'crlf', bom: true })
  await expect(projects.edit(saved.project.id, saved.project.revision, 'window', async (project, _moves, texts) => {
    await applyTextEdit({ entry: created.entry, project }, 'text.save', { assetId: asset.id, content: '旧版本', base: before.hash }, texts)
  })).rejects.toThrow('已在磁盘上变更')

  const undone = await projects.undo(saved.project.id, saved.project.revision)
  expect(await readFile(file, 'utf8')).toBe('\uFEFF# 标题\r\n\r\n正文\r\n')
  const redone = await projects.redo(undone.project.id, undone.project.revision)
  expect(await readFile(file, 'utf8')).toBe('\uFEFF# 标题\r\n\r\n新正文\r\n')
  const back = await projects.undo(redone.project.id, redone.project.revision)
  const removed = await projects.undo(back.project.id, back.project.revision)
  expect(removed.project.assets).toEqual([])
  await expect(readFile(file)).rejects.toMatchObject({ code: 'ENOENT' })
})

it('新建文本时可写入初始模板内容并保留字节统计', async () => {
  const { projects, open } = await fixture()
  let meta: TextSaved | undefined
  const content = '# 故事大纲\r\n\r\n## 第一章\r\n初遇\r\n'
  const created = await projects.edit(open.project.id, open.project.revision, 'window', async (project, _moves, texts) => {
    meta = await applyTextEdit({ entry: open.entry, project }, 'text.create', { name: '大纲', format: 'md', content }, texts)
  })
  const asset = created.project.assets[0]
  const file = join(dirname(created.entry.file), asset.path)
  expect(await readFile(file, 'utf8')).toBe('# 故事大纲\n\n## 第一章\n初遇\n')
  expect(meta).toMatchObject({ assetId: asset.id, bytes: Buffer.byteLength('# 故事大纲\n\n## 第一章\n初遇\n'), lineEnding: 'lf', bom: false })
  expect((await readTextAsset(created, asset.id)).content).toBe('# 故事大纲\n\n## 第一章\n初遇\n')
})

it('文本导入复用素材目录、标签与重名规则', async () => {
  const { root, projects, open } = await fixture()
  const source = join(root, '章节.txt')
  await writeFile(source, '第一章')
  let draft: OpenProject = open
  const imported = await projects.edit(open.project.id, open.project.revision, 'window', async (project, moves) => {
    await applyAssetEdit({ entry: open.entry, project }, 'assets.import', { paths: [source], folderId: 'text' }, undefined, moves)
  })
  const first = imported.project.assets[0]
  expect(first).toMatchObject({ name: '章节.txt', kind: 'text', folderId: 'text', textFormat: 'plain' })
  expect(first.path).toBe('assets/文本/素材/章节.txt')
  const secondSource = join(root, '章节.md')
  await writeFile(secondSource, '# 章节')
  const again = await projects.edit(imported.project.id, imported.project.revision, 'window', async (project, moves) => {
    await applyAssetEdit({ entry: open.entry, project }, 'assets.import', { paths: [secondSource], folderId: 'text' }, undefined, moves)
  })
  expect(again.project.assets[1]).toMatchObject({ kind: 'text', textFormat: 'markdown', folderId: 'text' })
  await expect(projects.edit(again.project.id, again.project.revision, 'window', async (project, moves) => {
    await applyAssetEdit({ entry: open.entry, project }, 'assets.import', { paths: [secondSource], folderId: 'image' }, undefined, moves)
  })).rejects.toThrow('图像目录只接收图片')
  draft = again
  expect(draft.project.assets.length).toBe(2)
  await expect(projects.edit(draft.project.id, draft.project.revision, 'window', async (project, _moves, texts) => {
    await applyTextEdit({ entry: open.entry, project }, 'text.create', { name: '笔记.md', format: 'md' }, texts)
  })).resolves.toMatchObject({ project: { assets: expect.arrayContaining([expect.objectContaining({ name: '笔记.md' })]) } })
})
