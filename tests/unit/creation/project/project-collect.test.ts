import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { unpackProject } from '../../../../src/main/creation/archive'
import { projectCollect } from '../../../../src/main/creation/project-collect'
import type { CreationProject, OpenProject } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

async function fixture() {
  const root = await mediaRoot('oneiron-collect-')
  const file = join(root, '选段.oneironpack')
  const entry = { id: 'original', file: join(root, 'book.oneironproj'), name: '画册', openedAt: 1 }
  const open: OpenProject = { entry, project: {
    version: 1, id: entry.id, name: entry.name, revision: 5, updatedAt: 1, types: [], entities: [], sequences: [],
    assets: ['photo', 'result', 'missing', 'story'].map(id => ({ id, name: id, kind: id === 'story' ? 'text' : 'image',
      path: id === 'story' ? 'assets/story.md' : `assets/${id}.png`, folder: '', tags: [], updatedAt: 1 })),
    jobs: [{ id: 'recipe', status: 'done', createdAt: 1, outputId: 'result', remote: { id: 'private' },
      input: { kind: 'image', provider: 'kling', prompt: '封面', assetIds: ['photo'] } }],
    library: { ratings: { photo: 4, missing: 1 }, covers: {}, groups: {} }
  } }
  const assets = join(root, 'assets')
  await mkdir(assets)
  await writeFile(join(assets, 'story.md'), '@【封面#result】')
  for (const id of ['photo', 'result']) await writeFile(join(assets, `${id}.png`), id)
  return { open, root, file }
}

it('按文本引用追到产物和任务原件，跳过无关缺件并保留原工程', async () => {
  const { open, root, file } = await fixture()
  const before = structuredClone(open)
  const run = (op: string, args: Record<string, unknown>) => projectCollect(open, op, args, () => {})
  await expect(run('project.validate', {})).resolves.toMatchObject({ valid: false, missing: [{ assetId: 'missing' }] })
  const args = { assetIds: ['story'], file }
  await expect(run('project.collect', args)).resolves.toMatchObject({ valid: true, counts: { assets: 3, jobs: 1 }, file })
  const project: CreationProject = JSON.parse(await readFile(await unpackProject(file, root), 'utf8'))
  expect(project.assets.map(a => a.id)).toEqual(['photo', 'result', 'story'])
  expect(project.library?.ratings).toEqual({ photo: 4 })
  expect(project.jobs[0]).not.toHaveProperty('remote')
  expect(project.id).not.toBe(open.project.id)
  expect(open).toEqual(before)
  const bytes = await readFile(file)
  await expect(run('project.collect', args)).rejects.toMatchObject({ code: 'EEXIST' })
  expect(await readFile(file)).toEqual(bytes)
})

it('归档清理历史任务失效的选角，保留提示词和原件检查，只计入完成任务', async () => {
  const { open, root, file } = await fixture()
  open.project.assets = open.project.assets.filter(a => a.id !== 'missing')
  const [job] = open.project.jobs
  job.input.entities = [{ entityId: 'removed', variantId: 'old' }]
  job.draft = { prompt: '@〔旧角色#removed/old〕', assetIds: ['photo'] }
  open.project.jobs.push({ id: 'draft', status: 'draft', createdAt: 2, input: job.input })
  const collect = (args = {}) => projectCollect(open, 'project.collect', { file, ...args }, () => {})
  await expect(collect({ jobId: 'draft' })).rejects.toThrow('只收集已完成任务')
  job.references = [{ ...open.project.assets[0], path: 'assets/old.png' }]
  await expect(collect()).rejects.toThrow('缺失')
  await writeFile(join(root, 'assets/old.png'), 'original')
  const before = structuredClone(open)
  await expect(collect()).resolves.toMatchObject({ counts: { jobs: 1 } })
  const packed: CreationProject = JSON.parse(await readFile(await unpackProject(file, root), 'utf8'))
  expect(packed.jobs).toMatchObject([{ input: { entities: [] }, draft: job.draft }])
  expect(open).toEqual(before)
})

it('从本地音频旧版本追到生产节点及其输入，普通固定素材保留原范围', async () => {
  const { open, root, file } = await fixture()
  const [photo, result] = open.project.assets
  photo.kind = result.kind = 'audio'
  open.project.jobs = []
  const base = { kind: 'audio', x: 0, y: 0, prompt: '', settings: { provider: 'local' } } as const
  open.project.nodes = [
    { ...base, id: 'source', inputs: [], assetId: photo.id },
    { ...base, id: 'mix', inputs: ['source'], audioOutputs: [{ assetId: result.id, createdAt: 1 }] }
  ]
  await expect(projectCollect(open, 'project.validate', { assetId: photo.id }, () => {}))
    .resolves.toMatchObject({ counts: { nodes: 0, assets: 1 } })
  await expect(projectCollect(open, 'project.collect', { assetId: result.id, file }, () => {}))
    .resolves.toMatchObject({ counts: { nodes: 2, assets: 2, jobs: 0 } })
  const packed: CreationProject = JSON.parse(await readFile(await unpackProject(file, root), 'utf8'))
  expect(packed.nodes).toEqual(open.project.nodes)
  expect(packed.assets.map(a => a.id)).toEqual([photo.id, result.id])
})

it('缺件、空选择和发布前撤权均保留原目录', async () => {
  const { open, root, file } = await fixture()
  const before = await readdir(root)
  await expect(projectCollect(open, 'project.collect', { file }, () => {})).rejects.toThrow('缺失')
  await expect(projectCollect(open, 'project.collect', { file, assetIds: [] }, () => {})).rejects.toThrow('请选择')
  let calls = 0
  await expect(projectCollect(open, 'project.collect', { file, assetId: 'photo' }, () => {
    if (++calls === 2) throw new Error('撤权')
  })).rejects.toThrow('撤权')
  expect(await readdir(root)).toEqual(before)
})
