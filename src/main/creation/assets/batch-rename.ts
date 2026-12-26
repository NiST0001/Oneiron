import { basename } from 'node:path'
import type { CreationProject } from '../../../shared/creation'
import { diskKey } from '../folders'
import { byId } from './common'
import { originalRename, updatePaths, type AssetRename } from './files'

// Resolve every name against the same snapshot, including shared originals and swaps.
export function planBatchRename(project: CreationProject, args: unknown): AssetRename[] {
  const names = (args as { names?: unknown } | null)?.names
  if (!Array.isArray(names) || !names.length) throw new Error('请选择要重命名的素材')
  const assets = byId(project.assets)
  const planned = new Map<string, AssetRename>()
  for (const item of names) {
    if (typeof item?.id !== 'string' || typeof item.name !== 'string') throw new Error('请提供素材编号和文件名')
    const move = originalRename(assets.get(item.id), item.name.trim())
    const previous = planned.get(move.from)
    if (previous && previous.to !== move.to) throw new Error(`同一原件指定了多个名称：${basename(move.from)}`)
    planned.set(move.from, move)
  }
  const used = new Set(project.assets.filter(a => !planned.has(a.path)).map(a => diskKey(a.path)))
  const moves: AssetRename[] = []
  for (const move of planned.values()) {
    const { from, to } = move
    const key = diskKey(to)
    if (used.has(key)) throw new Error(`已有同名文件：${basename(to)}`)
    used.add(key)
    if (from !== to) moves.push(move)
  }
  return moves
}

export async function batchRename(project: CreationProject, args: unknown, pending?: AssetRename[]): Promise<void> {
  const moves = planBatchRename(project, args)
  const changes = new Map(moves.map(({ from, to }) => [from, to]))
  const updatedAt = Date.now()
  for (const asset of project.assets) if (changes.has(asset.path)) asset.updatedAt = updatedAt
  updatePaths(project, changes)
  if (pending) for (const move of moves) pending.push(move)
}
