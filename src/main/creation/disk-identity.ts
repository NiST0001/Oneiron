import { createHash } from 'node:crypto'
import { lstat, open } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import type { CreationProject } from '../../shared/creation'
import { assetDirectories } from './folders'

export type Stamp = { key: string; content?: string; ctime?: string; fingerprint?: string }
export type DiskIndex = Record<string, Stamp>

async function metadata(file: string): Promise<Stamp | undefined> {
  const s = await lstat(file, { bigint: true }).catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  if (!s || !s.isDirectory() && !s.isFile()) return
  const key = `${s.dev}:${s.ino}:${s.birthtimeNs}`
  return s.isDirectory() ? { key } : { key, content: `${s.size}:${s.mtimeNs}`, ctime: String(s.ctimeNs) }
}

// Read small originals in full. For a large video, sample nine evenly spaced
// blocks including both ends; the cost stays fixed regardless of its duration.
async function fingerprint(file: string, size: number) {
  if (!size) return
  const blocks = size > 4 * 1024 * 1024 ? 9 : 1
  const buffer = Buffer.allocUnsafe(blocks === 1 ? size : 64 * 1024)
  const hash = createHash('sha256').update(size + ':')
  const handle = await open(file, 'r')
  try {
    for (let i = 0; i < blocks; i++) {
      const position = blocks === 1 ? 0 : Math.floor((size - buffer.length) * (i / (blocks - 1)))
      let offset = 0
      while (offset < buffer.length) {
        const { bytesRead } = await handle.read(buffer, offset, buffer.length - offset, position + offset)
        if (!bytesRead) return
        offset += bytesRead
      }
      hash.update(buffer)
    }
    return hash.digest('hex')
  } finally { await handle.close() }
}

function unchanged(a: Stamp, b: Stamp) {
  return a.key === b.key && a.content === b.content && a.ctime === b.ctime
}

// Older indexes carry size and mtime only. Learn their fingerprints on the
// first scan without invalidating every preview or reviving retired originals.
export function sameContent(previous: Stamp, current: Stamp) {
  return previous.content === current.content && (!previous.fingerprint || previous.fingerprint === current.fingerprint)
}

const observed = new WeakMap<Stamp, number>()

export async function stamp(file: string, previous?: Stamp, sample = true): Promise<Stamp | undefined> {
  const info = await metadata(file)
  if (!info?.content) return info
  if (previous && unchanged(previous, info) && (previous.fingerprint || !sample)) return previous
  observed.set(info, performance.now())
  if (sample) {
    const size = Number(info.content.split(':', 1)[0])
    try {
      const value = await fingerprint(file, size)
      if (value) info.fingerprint = value
    }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
      return
    }
  }
  return info
}

// Start the settling window at scan time, so even sequential consumers of an
// already scanned batch share the wait. Recheck metadata only, never the bytes.
export async function stable(file: string, info: Stamp): Promise<boolean> {
  const start = observed.get(info)
  if (start !== undefined) {
    const remaining = 120 - (performance.now() - start)
    if (remaining > 0) await delay(remaining)
  }
  const current = await metadata(file)
  return !!current && unchanged(info, current)
}

// Index only published paths. A concurrent external drop must remain a new file
// until its metadata and folder have both been adopted by a desktop scan.
export async function publishedIndex(root: string, project: CreationProject, previous: DiskIndex): Promise<DiskIndex> {
  const directories = assetDirectories(project)
  const paths = new Set([...directories.values(), ...project.assets.map(a => a.path), ...project.retiredEntityPaths ?? []])
  const index: DiskIndex = {}
  for (const path of paths) {
    const info = previous[path] ?? await stamp(join(root, path))
    if (info) index[path] = info
  }
  // Only trust sidecars read successfully during reconciliation.
  for (const entity of project.entities) {
    const path = directories.get('group:entity:' + entity.id) + '/entity.json'
    if (previous[path]) index[path] = previous[path]
  }
  return index
}

function unique(index: DiskIndex, field: 'key' | 'fingerprint') {
  const paths = new Map<string, string | undefined>()
  for (const [path, info] of Object.entries(index)) {
    const value = info[field]
    if (value) paths.set(value, paths.has(value) ? undefined : path)
  }
  return paths
}

export function match(previous: DiskIndex, current: DiskIndex) {
  const moved = new Map<string, string>()
  const taken = new Set<string>()
  for (const field of ['key', 'fingerprint'] as const) {
    const targets = unique(current, field)
    for (const [value, path] of unique(previous, field)) {
      const target = targets.get(value)
      if (!path || !target || path === target || moved.has(path) || taken.has(target)) continue
      // Only infer a copy-and-delete between a vanished path and a new path.
      // Replacing an existing file keeps its own references, even with identical bytes.
      if (field === 'fingerprint' && (current[path] || previous[target])) continue
      moved.set(path, target)
      taken.add(target)
    }
  }
  return (path: string) => moved.get(path) ?? (current[path] && !taken.has(path) ? path : undefined)
}
