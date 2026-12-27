import { expect, it } from 'vitest'
import { assetAnalysis } from '../../../../src/main/creation/asset-analysis'
import type { OpenProject } from '../../../../src/shared/creation'

function fixture(): OpenProject {
  const entry = { id: 'p', name: '画集', file: 'p.oneironproj', openedAt: 1 }
  return { entry, project: {
    id: 'p', name: entry.name, version: 1, revision: 2, updatedAt: 1, types: [], entities: [], sequences: [],
    assets: ['a', 'b', 'c'].map(id => ({ id, kind: 'image', folder: '', name: id, path: `assets/${id}.png`,
      width: 600, height: 900, updatedAt: 1, tags: ['旧标签', '图片'], jobId: id === 'b' ? 'first' : undefined })),
    jobs: [
      { id: 'first', status: 'done', createdAt: 1, input: { kind: 'image', provider: 'local', prompt: '', assetIds: ['a'] } },
      { id: 'second', status: 'done', createdAt: 2, input: { kind: 'image', provider: 'kling', prompt: '', assetIds: ['b'] }, outputIds: ['c'] },
      { id: 'other', status: 'draft', createdAt: 3, input: { kind: 'image', provider: 'local', prompt: '', assetIds: ['a'] } }
    ]
  } }
}

it('图谱沿真实生成链逐层追溯，来源与去向分开，跳过共享来源的旁支', async () => {
  const open = fixture(), before = structuredClone(open)
  await expect(assetAnalysis(open, 'assets.graph', { assetId: 'b' })).resolves.toMatchObject({
    nodes: [{ key: 'asset:b', depth: 0 }, { key: 'job:first', depth: 1 }, { key: 'asset:a', depth: 2 },
      { key: 'job:second', depth: 1 }, { key: 'asset:c', depth: 2 }]
  })
  await expect(assetAnalysis(open, 'assets.graph', { assetId: 'c', direction: 'upstream', depth: 2 })).resolves.toMatchObject({
    edges: [{ from: 'job:second', to: 'asset:c', role: 'output' }, { from: 'asset:b', to: 'job:second', role: 'input' }]
  })
  expect(open).toEqual(before)
  open.project.jobs[0].input.assetIds.push('b')
  await expect(assetAnalysis(open, 'assets.graph', { assetId: 'b', direction: 'downstream', depth: 10 })).resolves.toMatchObject({
    nodes: [{ key: 'asset:b' }, { key: 'job:first' }, { key: 'job:second' }, { key: 'asset:c' }]
  })
})

it('裸实体引用沿展示变体建立图谱，显式变体保持各自去向', async () => {
  const open = fixture()
  open.project.entities.push({ id: 'e', name: '主角', typeId: '', updatedAt: 1, variantMode: 'only',
    displayVariantId: 'v2', assetIds: [], values: {}, description: '', variants: [
      { id: 'v1', name: '白天', assetIds: ['a'] }, { id: 'v2', name: '夜晚', assetIds: ['b'] }
    ] })
  open.project.jobs = open.project.jobs.slice(0, 2)
  for (const [i, job] of open.project.jobs.entries()) {
    job.input.assetIds = []
    job.input.entities = [i ? { entityId: 'e', variantId: 'v1' } : { entityId: 'e' }]
    delete job.outputIds
  }
  delete open.project.assets[1].jobId
  for (const [assetId, variant, job] of [['a', 'v1', 'second'], ['b', 'v2', 'first']]) {
    await expect(assetAnalysis(open, 'assets.graph', { assetId, direction: 'downstream' })).resolves.toMatchObject({
      nodes: [{ key: 'asset:' + assetId }, { key: 'variant:e:' + variant }, { key: 'job:' + job }]
    })
  }
})

it('自动标签预览列出依据，应用仅追加缺失标签并同步目录，重复应用保持原状态', async () => {
  const open = fixture(), before = structuredClone(open), args = { ids: ['c', 'c'] }
  const preview = await assetAnalysis(open, 'assets.autoTag', { ...args, preview: true })
  expect(open).toEqual(before)
  expect(preview).toMatchObject({ preview: true, changes: [{ assetId: 'c', added: ['PNG', '竖版', 'kling'], reasons: [
    { rule: 'kind', evidence: 'image' }, { rule: 'format', evidence: 'assets/c.png' },
    { rule: 'orientation', evidence: '600×900' }, { rule: 'provider', evidence: 'job:second / kling' }
  ] }] })
  expect(await assetAnalysis(open, 'assets.autoTag', args)).toEqual({ ...preview, preview: false })
  expect(open.project.assets[2].tags).toEqual(['旧标签', '图片', 'PNG', '竖版', 'kling'])
  expect(open.project.libraryTags).toEqual(open.project.assets[2].tags)
  expect(open.project.assets[0]).toEqual(before.project.assets[0])
  const saved = structuredClone(open)
  await assetAnalysis(open, 'assets.autoTag', args)
  expect(open).toEqual(saved)
  await expect(assetAnalysis(open, 'assets.autoTag', { assetId: 'a', rules: ['provider'] })).resolves.toMatchObject({ changes: [{ added: [], reasons: [] }] })
})
