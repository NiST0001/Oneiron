import { createHash } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { stat } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import type { Asset, CreationProject, OpenProject } from '../../shared/creation'
import { runMedia } from './programs'

type Original = { file: string; ids: string[]; images: string[]; stamp: string }
type Frame = { pixels: Buffer; blocks: Uint16Array; brightness: number }
// Retain only successful samples from the last scan, never original media.
let samples = new Map<string, Frame>()
type Match = { frame: Frame; ids: string[]; variants: number }

async function identity(file: string) {
  const info = await stat(file, { bigint: true }).catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  if (!info?.isFile()) return
  const { dev, ino, birthtimeNs, mtimeNs, size } = info
  return { size, stamp: `${dev}:${ino}:${birthtimeNs}:${mtimeNs}:${size}` }
}

async function digest(file: string) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  return hash.digest('hex')
}

// Downsample the first frame of the original, independent of the preview cache.
async function sample({ file, stamp }: Pick<Original, 'file' | 'stamp'>) {
  const pixels = Buffer.allocUnsafe(16 * 16 * 4)
  let used = 0
  const result = await runMedia('ffmpeg', dirname(file), [
    '-nostdin', '-v', 'error', '-protocol_whitelist', 'file', '-i', `file:${file}`,
    '-map', '0:V:0', '-frames:v', '1', '-vf', 'scale=16:16:flags=area',
    '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1'
  ], undefined, chunk => { used += chunk.copy(pixels, used) }).catch(() => null)
  if (result === undefined) return null // FFmpeg unavailable for this scan.
  if (result?.exitCode !== 0 || used !== pixels.length) return
  // A rename during decoding may have put another original at this path.
  if ((await identity(file))?.stamp !== stamp) return
  const blocks = new Uint16Array(4 * 4 * 4)
  let sum = 0
  for (let y = 0; y < 16; y++) {
    for (let x = 0; x < 16; x++) {
      const i = (y * 16 + x) * 4
      const block = (Math.floor(y / 4) * 4 + Math.floor(x / 4)) * 4
      const alpha = pixels[i + 3]
      for (let c = 0; c < 3; c++) {
        const value = Math.round(pixels[i + c] * alpha / 255)
        pixels[i + c] = value
        blocks[block + c] += value
        sum += value
      }
      blocks[block + 3] += alpha
    }
  }
  return { pixels, blocks, brightness: sum / (16 * 16 * 3) }
}

// Compare spatial colour and opacity, not just edges (e.g. solid swatches).
const tolerance = 16
const budget = tolerance ** 2 * 16 * 16 * 3
function squaredError(a: Uint8Array | Uint16Array, b: Uint8Array | Uint16Array, limit: number) {
  let error = 0
  for (let i = 0; i < a.length; i++) {
    error += (a[i] - b[i]) ** 2
    if (error > limit) break
  }
  return error
}

function visualError(a: Frame, b: Frame, limit = budget) {
  // Each 4×4 channel sum satisfies (Σd)² ≤ 16 Σd². Only reject proven mismatches.
  if (limit === budget && squaredError(a.blocks, b.blocks, 16 * budget) > 16 * budget) return Infinity
  return squaredError(a.pixels, b.pixels, limit)
}

function score(error: number) {
  return 100 * (1 - Math.sqrt(error / (16 * 16 * 4)) / 255)
}

export function assetLabel({ id, name }: Asset) { return { id, name } }

export async function imageReport(open: OpenProject, op: 'assets.compare' | 'assets.similar', args: Record<string, unknown>) {
  const images = open.project.assets.filter(a => a.kind === 'image')
  const ids = op === 'assets.compare' ? args.assetIds : [args.assetId]
  if (!Array.isArray(ids) || ids.length !== (op === 'assets.compare' ? 2 : 1)) throw new Error('请指定两张图片的素材 ID')
  const selected = ids.map(id => {
    const image = images.find(a => a.id === id)
    if (!image) throw new Error('请指定当前工程中的图片素材 ID')
    return image
  })
  const next = new Map<string, Frame>()
  async function read(image: Asset) {
    const file = resolve(dirname(open.entry.file), image.path)
    const info = await identity(file)
    if (!info) return
    const { stamp } = info
    const frame = next.get(stamp) ?? samples.get(stamp) ?? await sample({ file, stamp })
    if (frame) next.set(stamp, frame)
    return frame
  }
  const source = selected[0]
  const reference = await read(source)
  if (!reference) throw new Error('图片采样失败，请检查工程原件和 FFmpeg')
  if (op === 'assets.compare') {
    const other = await read(selected[1])
    if (!other) throw new Error('图片采样失败，请检查工程原件和 FFmpeg')
    const error = visualError(reference, other, Infinity)
    return { assets: selected.map(assetLabel), similarity: score(error), similar: error <= budget }
  }
  const matches = []
  let skipped = 0
  for (const image of images) {
    if (image === source) continue
    const frame = await read(image)
    if (!frame) { skipped++; continue }
    const error = visualError(reference, frame)
    if (error <= budget) matches.push({ ...assetLabel(image), similarity: score(error) })
  }
  samples = next
  return { source: assetLabel(source), matches: matches.sort((a, b) => b.similarity - a.similarity), skipped }
}

export async function findDuplicates(project: CreationProject | OpenProject): Promise<{ exact: string[][]; similar: string[][]; skipped?: number }> {
  const root = 'entry' in project ? dirname(project.entry.file) : ''
  const assets = 'entry' in project ? project.project.assets : project.assets
  const paths = new Map<string, Original>()
  for (const asset of assets) {
    const file = resolve(root, asset.path)
    const item: Original = paths.get(file) ?? { file, ids: [], images: [], stamp: '' }
    item.ids.push(asset.id)
    if (asset.kind === 'image') item.images.push(asset.id)
    paths.set(file, item)
  }

  // Only equal lengths require a full streaming read, including large videos.
  const sizes = new Map<bigint, Original[]>()
  for (const item of paths.values()) {
    const info = await identity(item.file)
    if (!info) continue
    item.stamp = info.stamp
    const bucket = sizes.get(info.size) ?? []
    bucket.push(item)
    sizes.set(info.size, bucket)
  }
  const exact: string[][] = [], images: Original[] = []
  for (const bucket of sizes.values()) {
    const groups = new Map<string, Original>()
    for (const item of bucket) {
      const key = bucket.length === 1 ? '' : await digest(item.file)
      const first = groups.get(key)
      if (!first) groups.set(key, item)
      else {
        if (!first.images.length && item.images.length) {
          first.file = item.file
          first.stamp = item.stamp
        }
        first.ids.push(...item.ids)
        first.images.push(...item.images)
      }
    }
    for (const group of groups.values()) {
      if (group.ids.length > 1) exact.push(group.ids)
      if (group.images.length) images.push(group)
    }
  }

  // One decoder at a time, once per distinct image. A match must resemble the
  // first image in its group; chains of small changes cannot drift indefinitely.
  const buckets = new Map<number, Match[]>()
  const similar: string[][] = []
  if (images.length < 2) return { exact, similar }
  const previous = samples, next = new Map<string, Frame>()
  let skipped = 0, unavailable = false
  for (const image of images) {
    const frame: Frame | null | undefined = previous.get(image.stamp) ?? (unavailable ? null : await sample(image))
    if (!frame) {
      unavailable = frame === null
      skipped += image.images.length
      continue
    }
    next.set(image.stamp, frame)
    const key = Math.floor(frame.brightness / tolerance)
    let match: Match | undefined
    for (let i = key - 1; i <= key + 1 && !match; i++) {
      match = buckets.get(i)?.find(group => visualError(group.frame, frame) <= budget)
    }
    if (match) {
      match.ids.push(...image.images)
      if (++match.variants === 2) similar.push(match.ids)
    } else {
      const bucket = buckets.get(key) ?? []
      bucket.push({ frame, ids: image.images, variants: 1 })
      buckets.set(key, bucket)
    }
  }
  samples = next
  return skipped ? { exact, similar, skipped } : { exact, similar }
}
