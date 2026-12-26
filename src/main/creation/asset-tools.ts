import { stat } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import type { Asset, OpenProject } from '../../shared/creation'
import { planBatchRename } from './assets/batch-rename'
import { byId, original, strings } from './assets/common'
import { assetLayout, primary } from './folders'

type SearchHit = Pick<Asset, 'id' | 'name' | 'path' | 'kind' | 'tags' | 'updatedAt' | 'width' | 'height' | 'duration' | 'jobId'>
  & { folderId: string; rating: number; bytes?: number }

const sortKeys = new Map<string, (asset: SearchHit) => string | number>([
  ['name', a => a.name], ['path', a => a.path], ['kind', a => a.kind], ['rating', a => a.rating],
  ['tags', a => a.tags.join(',')], ['updated', a => a.updatedAt], ['duration', a => a.duration ?? 0],
  ['size', a => a.bytes ?? 0], ['dimensions', a => (a.width ?? 0) * (a.height ?? 0)]
])

async function fileSize(open: OpenProject, asset: Asset) {
  const info = await stat(join(dirname(open.entry.file), asset.path)).catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  return info?.isFile() ? info.size : undefined
}

function inRange(value: number | undefined, min: unknown, max: unknown) {
  return (typeof min !== 'number' || value !== undefined && value >= min)
    && (typeof max !== 'number' || value !== undefined && value <= max)
}

export async function assetReport(open: OpenProject, op: string, args: Record<string, unknown>) {
  const { project } = open
  if (op === 'assets.batchRename' && args.preview === true) {
    return { preview: true, moves: planBatchRename(project, args) }
  }
  const { library, assets } = project
  const rating = (a: Asset) => library?.ratings[a.id] ?? 0
  if (op === 'assets.inspect') {
    const asset = byId(assets).get(String(args.assetId))
    const group = Object.entries(library?.groups ?? {}).find(([, g]) => g.ids.includes(asset.id))
    const job = project.jobs.find(j => j.id === asset.jobId || j.outputId === asset.id || j.outputIds?.includes(asset.id))
    return { asset: {
      ...original(asset), folderId: primary(asset), rating: rating(asset), bytes: await fileSize(open, asset),
      ...(group && { group: { id: group[0], ...group[1] } }),
      ...(job && { generation: { id: job.id, createdAt: job.createdAt, status: job.status, input: job.input } })
    } }
  }
  if (op !== 'assets.search') throw new Error(`未知素材查询：${op}`)
  const terms = String(args.query ?? '').toLowerCase().split(/\s+/).filter(Boolean)
  const kinds = strings(args.kinds ?? (args.kind ? [args.kind] : []))
  const tags = strings(args.tags ?? [])
  const { folderId, sort, minBytes, maxBytes } = args
  const key = sortKeys.get(String(sort))
  if (sort && !key) throw new Error(`未知素材排序：${sort}`)
  const layout = folderId !== undefined || terms.length ? assetLayout(project) : undefined
  const branch = new Set<string>()
  if (typeof folderId === 'string' && (folderId !== 'folder:' || args.recursive === false)) {
    branch.add(folderId)
    if (args.recursive !== false) for (const node of layout!.tree) {
      if (!node.shortcut && branch.has(node.parent)) branch.add(node.id)
    }
  }
  const results: SearchHit[] = []
  for (const asset of assets) {
    const { id, name, path, kind, tags: labels, updatedAt, width, height, duration, jobId } = asset
    const parent = primary(asset), stars = rating(asset)
    if (kinds.length && !kinds.includes(kind) || tags.length && !labels.some(t => tags.includes(t))
      || branch.size && !branch.has(parent) && !asset.links?.some(link => branch.has(link))
      || !inRange(stars, args.minRating, args.maxRating) || !inRange(width, args.minWidth, args.maxWidth)
      || !inRange(height, args.minHeight, args.maxHeight) || !inRange(duration, args.minDuration, args.maxDuration)
      || !inRange(updatedAt, args.minUpdatedAt, args.maxUpdatedAt)) continue
    if (terms.length) {
      const paths = [parent, ...(asset.links ?? [])].map(id => layout!.directories.get(id))
      const text = [id, name, path, ...labels, ...paths].join('\n').toLowerCase()
      if (!terms.every(term => text.includes(term))) continue
    }
    const bytes = sort === 'size' || minBytes !== undefined || maxBytes !== undefined ? await fileSize(open, asset) : undefined
    if (inRange(bytes, minBytes, maxBytes)) results.push({ id, name, path, kind, tags: labels, folderId: parent,
      updatedAt, width, height, duration, jobId, rating: stars, bytes })
  }
  if (key) {
    const direction = args.descending === true ? -1 : 1
    results.sort((a, b) => {
      const x = key(a), y = key(b)
      return direction * (typeof x === 'number' && typeof y === 'number' ? x - y : String(x).localeCompare(String(y)))
    })
  }
  const offset = Math.max(0, Number(args.offset ?? 0))
  const end = args.limit === undefined ? undefined : offset + Math.max(0, Number(args.limit))
  return { total: results.length, assets: results.slice(offset, end) }
}
