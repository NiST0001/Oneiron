import { extname } from 'node:path'
import type { Asset, Clip } from '../../../shared/creation'

export function strings(value: unknown): string[] {
  if (!Array.isArray(value) || !value.every(item => typeof item === 'string')) throw new Error('请提供有效的列表')
  return value
}

export function byId<T extends { id: string }>(items: T[]) {
  const index = new Map(items.map(item => [item.id, item]))
  function get(id: string): T {
    const item = index.get(id)
    if (!item) throw new Error(`找不到工程资源：${id}`)
    return item
  }
  return { index, get }
}

export type ItemProgress = (completed: number, total: number) => void

// Count finished items, not elapsed time. Publication or failure belongs to the final reply.
export function reportItem(progress: ItemProgress | undefined, index: number, total: number) {
  if (progress && total > 1 && Math.floor(index * 100 / total) !== Math.floor((index - 1) * 100 / total)) {
    progress(index, total)
  }
}

export function* mediaBatch<T>(items: T[], progress?: ItemProgress) {
  for (const [index, item] of items.entries()) {
    reportItem(progress, index, items.length)
    yield item
  }
}

export function original({ thumbnail, waveform, waveforms, ...asset }: Asset): Asset { return asset }

// A level n Hald CLUT lays out (n²)³ RGB samples in an n³ × n³ square.
export function isHaldLut(asset: Asset): boolean {
  if (asset.kind !== 'image' || extname(asset.path).toLowerCase() !== '.png' || !asset.width || asset.width !== asset.height) return false
  const level = Math.round(Math.cbrt(asset.width))
  return level >= 2 && level <= 16 && level ** 3 === asset.width
}

export function activeLutId(clip: Clip): string | undefined {
  return clip.grade?.enabled === false ? undefined : clip.grade?.lutId
}
