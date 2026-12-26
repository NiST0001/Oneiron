import { join } from 'node:path'
import { mkdir, writeFile } from 'node:fs/promises'
import { expect, it } from 'vitest'
import { assetReport } from '../../../../src/main/creation/asset-tools'
import type { OpenProject } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

function fixture(root = ''): OpenProject {
  const entry = { id: 'art', name: '画册', openedAt: 0, file: join(root, 'project.oneironproj') }
  return { entry, project: {
    id: entry.id, name: entry.name, version: 1, revision: 3, updatedAt: 1, types: [], entities: [], sequences: [],
    libraryFolders: ['外景', '夜景'], folderLocations: [{ id: 'folder:夜景', name: '夜景', parent: 'folder:外景' }],
    library: { ratings: { a: 4, b: 5 }, covers: {}, groups: { g: { name: '湖', ids: ['a', 'b'], coverId: 'a' } } },
    assets: [
      { id: 'a', name: 'Lake.png', path: 'assets/Lake.png', kind: 'image', tags: ['蓝'], width: 1080, updatedAt: 1,
        folder: '', links: ['folder:夜景', 'folder:外景'], jobId: 'j', thumbnail: 'preview' },
      { id: 'b', name: 'lake2.png', path: 'assets/lake2.png', kind: 'image', tags: ['青'], width: 2048, updatedAt: 2,
        folder: '', links: ['folder:夜景'] },
      { id: 'c', name: 'lake.mp3', path: 'assets/lake.mp3', kind: 'audio', tags: ['蓝'], folder: '', updatedAt: 1 }
    ],
    jobs: [{ id: 'j', createdAt: 1, status: 'done', input: { provider: 'local', kind: 'image', prompt: '水', assetIds: [] },
      remote: { taskId: 'private' } }]
  } }
}

it('检索按链接与真实目录递归去重，组合条件后排序分页，缺少尺寸的素材跳过尺寸筛选', async () => {
  const open = fixture()
  const args = { folderId: 'folder:外景', query: 'lake 夜景', tags: ['青', '蓝'], kinds: ['video', 'image'],
    minRating: 4, minWidth: 1080, sort: 'rating', descending: true, limit: 1 }
  const search = (options = {}) => assetReport(open, 'assets.search', { ...args, ...options })
  await expect(search()).resolves.toMatchObject({ total: 2, assets: [{ id: 'b' }] })
  await expect(search({ offset: 1 })).resolves.toMatchObject({ total: 2, assets: [{ id: 'a' }] })
  await expect(search({ recursive: false })).resolves.toMatchObject({ total: 1, assets: [{ id: 'a' }] })
  await expect(assetReport(open, 'assets.search', { maxWidth: 1080 })).resolves.toMatchObject({ total: 1, assets: [{ id: 'a' }] })
})

it('详情含评分、版本和生成信息，略去缓存和远端记录，按需读取大小', async () => {
  const root = await mediaRoot('oneiron-asset-tools-')
  const open = fixture(root)
  await mkdir(join(root, 'assets'))
  await writeFile(join(root, 'assets/Lake.png'), 'abcd')
  const details = await assetReport(open, 'assets.inspect', { assetId: 'a' })
  expect(details).toMatchObject({ asset: { id: 'a', bytes: 4, rating: 4, group: { id: 'g', coverId: 'a' },
    generation: { id: 'j', input: { prompt: '水' } } } })
  expect(details).not.toHaveProperty('asset.thumbnail')
  expect(details).not.toHaveProperty('asset.generation.remote')
  await expect(assetReport(open, 'assets.search', { minBytes: 4 })).resolves.toMatchObject({ total: 1, assets: [{ id: 'a' }] })
})

it('批改名预览保留原快照，支持交换、沿用扩展名和检测重名', async () => {
  const open = fixture(), before = structuredClone(open)
  const names = [{ id: 'a', name: 'lake2' }, { id: 'b', name: 'Lake' }]
  await expect(assetReport(open, 'assets.batchRename', { preview: true, names })).resolves.toEqual({ preview: true, moves: [
    { id: 'a', from: 'assets/Lake.png', to: 'assets/lake2.png' },
    { id: 'b', from: 'assets/lake2.png', to: 'assets/Lake.png' }
  ] })
  await expect(assetReport(open, 'assets.batchRename', { preview: true, names: names.slice(0, 1) })).rejects.toThrow('同名')
  expect(open).toEqual(before)
})
