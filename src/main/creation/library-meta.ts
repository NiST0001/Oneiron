import { randomUUID } from 'node:crypto'
import type { CreationProject } from '../../shared/creation'
import { byId, strings } from './assets/common'
import { assetDirectories } from './folders'

export function organizeAssets(project: CreationProject, args: Record<string, unknown>) {
  project.library ??= { ratings: {}, covers: {}, groups: {} }
  const { ratings, covers, groups } = project.library
  const { rating, folderId, coverId, groupId, groupName, ungroup } = args
  const assets = byId(project.assets)
  if (typeof folderId === 'string') {
    if (!assetDirectories(project).has(folderId)) throw new Error('请选择已有文件夹')
    if (!coverId) delete covers[folderId]
    else {
      if (typeof coverId !== 'string' || assets.get(coverId).kind !== 'image') throw new Error('请选择图片作为文件夹封面')
      covers[folderId] = coverId
    }
    return
  }
  const ids = [...new Set(strings(args.ids ?? []))]
  for (const id of ids) assets.get(id)
  if (rating !== undefined) {
    if (!ids.length || typeof rating !== 'number' || !Number.isInteger(rating) || rating < 0 || rating > 5) {
      throw new Error('请选择素材和 0–5 星评分')
    }
    for (const id of ids) {
      if (rating) ratings[id] = rating
      else delete ratings[id]
    }
    return
  }
  const key = typeof groupId === 'string' && groupId ? groupId : randomUUID()
  const previous = Object.hasOwn(groups, key) ? groups[key] : undefined
  if ((groupId || ungroup) && !previous) throw new Error('请选择已有版本组')
  if (ungroup) {
    delete groups[key]
    return
  }
  const members = ids.length ? ids : previous?.ids
  if (!members || members.length < 2) throw new Error('请至少选择两份素材创建版本组')
  const selected = new Set(members)
  if (coverId && !selected.has(String(coverId))) throw new Error('请选择组内素材作为代表')
  if (ids.length) {
    for (const group of Object.values(groups)) group.ids = group.ids.filter(id => !selected.has(id))
  }
  groups[key] = {
    name: String(groupName ?? '').trim() || previous?.name || assets.get(members[0]).name,
    ids: members,
    coverId: String(coverId ?? previous?.coverId ?? '') || members[0]
  }
}

// Deletion, disk reconciliation and history restoration all publish through the same commit.
export function reconcileLibrary(project: CreationProject) {
  if (!project.library) return
  const { ratings, covers, groups } = project.library
  const { index } = byId(project.assets)
  const folders = Object.keys(covers).length ? assetDirectories(project) : undefined
  project.library = {
    ratings: Object.fromEntries(Object.entries(ratings).filter(([id]) => index.has(id))),
    covers: Object.fromEntries(Object.entries(covers).filter(([folder, id]) => folders?.has(folder) && index.get(id)?.kind === 'image')),
    groups: Object.fromEntries(Object.entries(groups).flatMap(([key, group]) => {
      const ids = group.ids.filter(id => index.has(id))
      const coverId = ids.includes(group.coverId) ? group.coverId : ids[0]
      return ids.length >= 2 ? [[key, { ...group, ids, coverId }] as const] : []
    }))
  }
}
