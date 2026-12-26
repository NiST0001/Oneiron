import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { projectReport, unusedEntityIds } from '../../../../src/main/creation/project-reports'
import type { Asset, CreationEntity, OpenProject } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

async function fixture() {
  const root = await mediaRoot('oneiron-project-report-')
  await mkdir(join(root, 'assets'))
  const asset = (id: string): Asset => ({ id, name: id, kind: 'image', path: `assets/${id}.png`, updatedAt: 1, folder: '', tags: [] })
  const entry = { id: 'book', file: join(root, 'book.oneironproj'), name: '画册', openedAt: 1 }
  const open: OpenProject = { entry, project: {
    version: 1, id: entry.id, name: entry.name, revision: 5, updatedAt: 1, types: [],
    assets: [asset('unused'), asset('photo'), asset('look'), asset('lut'), asset('take'),
      { ...asset('result'), jobId: 'job' }, { ...asset('text'), kind: 'text', path: 'assets/story.md' }],
    entities: ['演员', '配音', '闲置'].map((name): CreationEntity => ({ id: name, name, typeId: 'local', updatedAt: 1,
      description: '', values: {}, assetIds: [], customFields: [{ name: '造型', kind: 'image' }],
      variants: [{ id: 'v', name: '夏', values: name === '演员' ? { 造型: 'look' } : undefined }] })),
    jobs: [{ id: 'job', status: 'done', createdAt: 7, clipName: '夜行', remote: { runId: 'run-123', url: 'private' },
      input: { provider: 'kling', model: 'V3', kind: 'video', sequenceId: 'film', trackId: 'take1', prompt: '雨夜车站', assetIds: ['photo'] } }],
    nodes: [{ id: 'node', kind: 'image', x: 0, y: 0, inputs: [], assetId: 'photo', prompt: '', settings: { provider: 'kling' } },
      { id: 'downstream', kind: 'video', x: 1, y: 2, inputs: ['node'], prompt: '', settings: { provider: 'kling' } }],
    sequences: [{ id: 'film', name: '序章', width: 100, height: 100, fps: 25, fpsDen: 1, sampleRate: 48000, updatedAt: 1,
      tracks: [{ id: 'lane', kind: 'video', name: '轨道', start: 0, duration: 50,
        clips: [{ id: 'cut', assetId: 'result', start: 0, duration: 20, offset: 0, grade: { lutId: 'lut' } }],
        generations: [{ id: 'take1', kind: 'aiVideo', name: '候车', start: 20, duration: 30, clips: [], versions: ['take'],
          headTrim: { cues: [{ id: 'line', at: -1, text: '', entity: { entityId: '配音' } }] } }] }] }]
  } }
  for (const item of open.project.assets) await writeFile(join(root, item.path), item.kind === 'text' ? '@【旧名#photo】 @演员·夏走来' : '')
  return open
}

it('任务搜索同时匹配新旧片段名、服务回执和提示词，保留旧版产物身份', async () => {
  const open = await fixture()
  const result = await projectReport(open, 'jobs.search', { query: '序章 夜行 候车 雨夜 v3 RUN-123', status: 'done' })
  expect(result).toMatchObject({ jobs: [{ id: 'job', outputIds: ['result'] }] })
  expect(JSON.stringify(result)).not.toContain('private')
  expect(await projectReport(open, 'jobs.search', { provider: 'fal' })).toEqual({ total: 0, jobs: [] })
})

it('沿文本、变体、节点上游、调色和裁掉的配音定位依赖，保留原工程', async () => {
  const open = await fixture()
  const before = structuredClone(open)
  await expect(projectReport(open, 'assets.relations', { assetId: 'photo' })).resolves.toMatchObject({ relations: expect.arrayContaining([
    { from: { assetId: 'text' }, role: 'mention', assetId: 'photo' },
    { from: { jobId: 'job' }, role: 'input', assetId: 'photo' },
    { from: { nodeId: 'downstream' }, role: 'input', assetId: 'photo' }
  ]) })
  await expect(projectReport(open, 'entities.relations', { entityId: '演员' })).resolves.toMatchObject({ relations: expect.arrayContaining([
    { from: { assetId: 'text' }, role: 'mention', entityId: '演员', variantId: 'v' },
    { from: { entityId: '演员', variantId: 'v' }, role: '造型', assetId: 'look' }
  ]) })
  await expect(projectReport(open, 'project.dependencies', {})).resolves.toMatchObject({ dependencies: expect.arrayContaining([
    { from: { sequenceId: 'film', trackId: 'lane', clipId: 'cut' }, role: 'lut', assetId: 'lut' },
    { from: { sequenceId: 'film', trackId: 'take1', markId: 'line' }, role: 'cast', entityId: '配音' }
  ]) })
  await expect(unusedEntityIds(open)).resolves.toEqual(new Set(['闲置']))
  await expect(projectReport(open, 'assets.unused', {})).resolves.toMatchObject({ assets: [{ id: 'unused' }, { id: 'text' }] })
  expect(open).toEqual(before)
})

it('单独核对任务原件快照、失去登记的剪辑和磁盘缺件，坏标记后继续收集有效引用', async () => {
  const open = await fixture()
  const { project } = open
  await expect(projectReport(open, 'project.missing', {})).resolves.toEqual({ missing: [] })
  project.jobs[0].references = [{ ...project.assets[1], path: 'assets/old.png' }]
  project.assets[0].path = 'assets/missing.png'
  project.sequences[0].tracks[0].clips[0].assetId = 'lost'
  project.nodes![0].prompt = '@【无效#lost】 @演员·夏'
  await expect(projectReport(open, 'project.missing', {})).resolves.toMatchObject({ missing: expect.arrayContaining([
    expect.objectContaining({ role: 'input', assetId: 'photo', from: { jobId: 'job' } }),
    expect.objectContaining({ role: 'original', assetId: 'unused' }),
    expect.objectContaining({ role: 'clip', assetId: 'lost' }),
    expect.objectContaining({ token: '@【无效#lost】' })
  ]) })
  await expect(projectReport(open, 'entities.relations', { entityId: '演员' })).resolves.toMatchObject({ relations: expect.arrayContaining([
    { from: { nodeId: 'node' }, role: 'mention', entityId: '演员', variantId: 'v' }
  ]) })
})
