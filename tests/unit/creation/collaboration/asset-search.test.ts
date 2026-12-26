import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import type { CreationActor, OpenProject } from '../../../../src/shared/creation'
import { makeStaticPng } from '../../../fixtures/static-png'
import { hasMediaTools, media, mediaRoot } from '../fixtures'

const actor: CreationActor = { kind: 'session', id: 'artist', name: '画师' }

async function fixture() {
  const directory = await mediaRoot('oneiron-asset-search-')
  const workspace = new CreationWorkspace(join(directory, 'profile'))
  const guard = () => {}
  const { project } = await workspace.run({ op: 'create', args: { directory, name: '画册' } }, guard) as OpenProject
  const projectId = project.id
  const grant = () => workspace.run({ op: 'grants.set', args: { projectId, grants: [actor] } }, guard)
  const search = (op: string, revision: number, args: Record<string, unknown> = {}) => workspace.run({ op, args: { projectId, revision, ...args } }, guard, actor)
  const importImages = (paths: string[]) => workspace.run({ op: 'assets.import', args: { projectId, revision: project.revision, paths } }, guard) as Promise<OpenProject>
  return { directory, project, grant, search, importImages }
}

it('协作查重、找相似图和两图对比均核对工程授权与修订', async () => {
  const { project, grant, search } = await fixture()
  const queries = [
    ['assets.duplicates', {}], ['assets.similar', { assetId: 'a' }], ['assets.compare', { assetIds: ['a', 'b'] }]
  ] as const
  for (const [op, args] of queries) await expect(search(op, project.revision, args)).rejects.toThrow('授权')
  await grant()
  for (const [op, args] of queries) {
    await expect(search(op, project.revision - 1, args)).rejects.toMatchObject({ staleProject: { id: project.id, revision: project.revision } })
  }
})

it.runIf(hasMediaTools)('协作查询只返回素材身份和匹配结果，区分相同原件、缩放副本和异色图片，保留工程原文', async () => {
  const { directory, grant, search, importImages } = await fixture()
  const paths = ['原图', '副本', '缩小', '白色'].map(name => join(directory, `${name}.png`))
  await Promise.all(paths.slice(0, 3).map((path, i) => writeFile(path, makeStaticPng(i === 2 ? 16 : 32, 32))))
  await media('-f', 'lavfi', '-i', 'color=white:s=32x32', '-frames:v', '1', paths[3])
  const { entry, project } = await importImages(paths)
  const before = await readFile(entry.file)
  const { id: projectId, revision } = project
  const [source, copy, small, white] = project.assets.map(({ id, name }) => ({ id, name }))
  await grant()
  expect(await search('assets.duplicates', revision)).toEqual({
    projectId, revision, assets: expect.arrayContaining([source, copy, small]),
    duplicates: { exact: [[source.id, copy.id]], similar: [[source.id, copy.id, small.id]] }
  })
  expect(await search('assets.similar', revision, { assetId: source.id })).toEqual({
    projectId, revision, source, skipped: 0,
    matches: [{ ...copy, similarity: 100 }, { ...small, similarity: 100 }]
  })
  const compare = (other: typeof copy) => search('assets.compare', revision, { assetIds: [other.id, source.id] })
  await expect(compare(copy)).resolves.toEqual({ projectId, revision, assets: [copy, source], similarity: 100, similar: true })
  const different = await compare(white) as { similarity: number }
  expect(different).toEqual({ projectId, revision, assets: [white, source], similarity: expect.any(Number), similar: false })
  expect(different.similarity).toBeGreaterThanOrEqual(0)
  expect(different.similarity).toBeLessThan(100)
  expect(await readFile(entry.file)).toEqual(before)
})
