import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { libraryQuery } from '../../../../src/main/creation/workspace/query'
import { CreationProjects } from '../../../../src/main/creation/projects'
import { applyTextEdit } from '../../../../src/main/creation/texts'

it('只读分页返回现存撤销和重做步骤，跳过检查点及已舍弃的分支', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-project-history-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  const profile = join(root, 'profile')
  const projects = new CreationProjects(profile, () => 0)
  const open = await projects.create(join(root, 'work'), '写作')
  const { id } = open.project
  expect(await projects.editHistory(open, {})).toEqual({ offset: 0, items: [], nextOffset: null })
  const first = await projects.edit(id, open.project.revision, 'window', async (project, _, texts) => {
    await applyTextEdit({ entry: open.entry, project }, 'text.create', { name: '剧本', content: '私有正文' }, texts)
  })
  const second = await projects.edit(id, first.project.revision, '会话 · 编剧', project => { project.name = '新名称' })
  const undone = await projects.undo(id, second.project.revision)
  const saved = await projects.checkpoint(undone)
  const reader = new CreationProjects(profile, () => 0)
  const current = await reader.open(id)
  const page = await reader.editHistory(current, { limit: 1 })
  const desktop = libraryQuery({ op: 'project.history', args: { limit: 1 } }, false, () => {})
  expect(await desktop!(current, reader)).toEqual({ report: page })
  expect(page).toEqual({ offset: 0, nextOffset: 1, items: [
    { direction: 'undo', action: 'edit', origin: 'window', revision: first.project.revision, updatedAt: first.project.updatedAt }
  ] })
  const next = await reader.editHistory(current, { offset: page.nextOffset, limit: 1 })
  expect(next).toEqual({ offset: 1, nextOffset: null, items: [
    { direction: 'redo', action: 'undo', origin: '会话 · 编剧', revision: undone.project.revision, updatedAt: undone.project.updatedAt }
  ] })
  expect((await reader.editHistory(current, { direction: 'redo' })).items).toEqual(next.items)
  const branch = await reader.edit(id, saved.project.revision, 'window', project => { project.name = '另一个名称' })
  const report = await reader.editHistory(branch, {})
  expect(report.items.map(item => item.revision)).toEqual([branch.project.revision, first.project.revision])
  expect((await reader.editHistory(current, { direction: 'redo' })).items).toEqual(next.items)
  expect(reader.history(id)).toMatchObject({ canUndo: true, canRedo: false })
  expect((await reader.open(id)).project).toEqual(branch.project)
})
