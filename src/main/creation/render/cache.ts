import { createHash, randomUUID } from 'node:crypto'
import { mkdir, readdir, rename, rm, stat } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import type { Clip, OpenProject, Sequence } from '../../../shared/creation'
import { activeLutId } from '../assets'
import type { captionPlan } from '../captions'
import type { RenderSource } from './inputs'
import { render, renderArgs, type FilePlan, type RenderProgress } from './file'

function digest(parts: unknown[]) {
  return createHash('sha256').update(JSON.stringify(parts)).digest('hex')
}

// A live visit can read ahead up to the next visual edit. Keep the key local
// to these layers, so an audio edit or an unrelated cut can reuse the pixels.
export function previewSpan({ open, assets: index, cwd }: RenderSource, sequence: Sequence, { video, length }: { video: Clip[]; length: number },
  rows: ReturnType<typeof captionPlan>['rows'], start: number, width: number, height: number) {
  let end = length
  function visible(item: { start: number; duration: number }) {
    if (item.start > start) { end = Math.min(end, item.start); return false }
    const stop = item.start + item.duration
    if (stop <= start) return false
    end = Math.min(end, stop)
    return true
  }
  const layers = video.filter(visible)
  if (layers.length < 2 && !layers.some(c => c.speedKeys?.length || (c.speed ?? 1) !== 1 || c.animation ||
    c.grade || c.mask || c.key || c.transition || c.effects?.some(effect => effect.enabled !== false))) return
  // A cue that ended before this span may still have displaced a visible row.
  const captions = rows.filter(row => visible(row.cue))
  const ids = new Set(layers.flatMap(c => [c.assetId, activeLutId(c)]))
  const assets = Array.from(ids, id => id ? index.get(id) : undefined).filter(asset => asset !== undefined)
  const sources = assets.map(asset => resolve(cwd, asset.path))
  const key = digest([
    open.entry.file, open.project.id, sequence.id, sequence.width, sequence.height, sequence.fps, sequence.fpsDen,
    width, height, layers, captions, assets.map(({ id, kind, path, color, videoDecoder, width, height }) =>
      [id, kind, path, color, videoDecoder, width, height])
  ])
  return { key, end, length, sources }
}

const previews = new Map<string, Promise<string>>()

async function sourceStamps(plan: FilePlan) {
  return Promise.all(plan.sources.map(async source => {
    const { dev, ino, size, mtimeNs, ctimeNs } = await stat(source, { bigint: true })
    return [dev, ino, size, mtimeNs, ctimeNs].map(String)
  }))
}

// Publish only after FFmpeg and its pipes close. Paths are immutable for GPUI's image cache.
async function publishPreview(plan: FilePlan, file: string, progress?: RenderProgress, rangeStamps?: string) {
  const temporary = resolve(dirname(file), `${randomUUID()}.tmp`)
  try {
    await render(plan, temporary, '预览', progress)
    if (rangeStamps !== undefined && JSON.stringify(await sourceStamps(plan)) !== rangeStamps) {
      throw new Error('预渲染期间素材已变化，请重新渲染')
    }
    await rename(temporary, file)
  } catch (error) {
    await rm(temporary, { force: true })
    throw error
  }
  return file
}

// Posters and explicitly rendered ranges outlive the rolling monitor cache.
async function persistent(plan: FilePlan, file: string, progress?: RenderProgress, stamps?: string) {
  if ((await stat(file).catch(() => undefined))?.size) return file
  await mkdir(dirname(file), { recursive: true })
  return publishPreview(plan, file, progress, stamps)
}

async function rolling(plan: FilePlan, key: string, extension: 'png' | 'mp4', progress?: RenderProgress) {
  const cache = resolve(plan.cwd, 'Cache', 'Monitor')
  await mkdir(cache, { recursive: true })
  const pattern = new RegExp(`^\\d+-[a-f0-9]{64}\\.${extension}$`)
  const files = (await readdir(cache)).filter(name => pattern.test(name)).sort()
  const suffix = `-${key}.${extension}`
  const hit = files.find(name => name.endsWith(suffix))
  if (hit) return resolve(cache, hit)
  const file = resolve(cache, `${Date.now()}${suffix}`)
  await publishPreview(plan, file, progress)
  // Keep the eight most recent stills and two playback proxies independently.
  await Promise.allSettled(files.slice(0, extension === 'png' ? -7 : -1).map(name => rm(resolve(cache, name))))
  return file
}

export async function cachedPoster(plan: FilePlan) {
  const key = digest([renderArgs(plan), await sourceStamps(plan)])
  return persistent(plan, resolve(plan.cwd, 'Cache', 'Posters', `${key}.png`))
}

export type PlaybackRange = { start: number; end: number }
export type MonitorTarget = number | 'playback'

export async function cachedMonitor(plan: FilePlan, open: OpenProject, sequenceId: string, target: MonitorTarget,
  progress?: RenderProgress, range?: PlaybackRange) {
  const revision = range ? [range.start, range.end] : open.project.revision
  const stamps = await sourceStamps(plan)
  const key = digest([open.entry.file, open.project.id, revision, sequenceId, target, renderArgs(plan), stamps])
  let task = previews.get(key)
  if (!task) {
    const pending = range
      ? persistent(plan, resolve(plan.cwd, 'Cache', 'Monitor', 'Ranges', `${key}.mp4`), progress, JSON.stringify(stamps))
      : rolling(plan, key, target === 'playback' ? 'mp4' : 'png', progress)
    task = pending.finally(() => previews.delete(key))
    previews.set(key, task)
  }
  return task
}
