import { readdir } from 'node:fs/promises'
import { join, posix } from 'node:path'
import { stamp, type DiskIndex } from './disk-identity'

export async function scan(root: string, previous: DiskIndex, dirty?: ReadonlySet<string>) {
  const { mediaExtension } = await import('./media')
  const dirs = new Set<string>(), files = new Set<string>()
  const index: DiskIndex = {}
  const arrivals = new Set<string>()
  const children = new Map<string, Set<string>>()
  const probes = new Set<string>(), listings = new Set<string>()
  function attach(path: string) {
    const parent = posix.dirname(path)
    if (!children.has(parent)) children.set(parent, new Set())
    children.get(parent)!.add(path)
    return parent
  }
  function probe(path: string) {
    while (path.startsWith('assets/') && !probes.has(path)) {
      probes.add(path)
      path = attach(path)
    }
  }
  const full = !dirty || dirty.has('assets') || !previous.assets
  if (!full) {
    for (const [path, info] of Object.entries(previous)) {
      if (!path.startsWith('assets/')) continue
      const parent = attach(path)
      // Retired originals can outlive their former library directories.
      if (!previous[parent]) probe(parent)
      // Published indexes omit manifests. Keep real sidecars visible to the
      // entity reader even when this batch only mentions an unrelated file.
      if (info.content === undefined && !previous[path + '/entity.json'] && /^assets\/实体\/[^/]+\/[^/]+$/.test(path)) probe(path + '/entity.json')
    }
    for (const path of dirty) {
      probe(path)
      // A rename may report only one name. Enumerate its immediate siblings,
      // reusing their stamps and subtrees unless they also received an event.
      listings.add(posix.dirname(path))
    }
  }
  function record(path: string, info: DiskIndex[string]) {
    index[path] = info
    if (info.content === undefined) dirs.add(path)
    else files.add(path)
  }
  function reuse(path: string) {
    record(path, previous[path])
    for (const child of children.get(path) ?? []) reuse(child)
  }
  function forget(path: string) {
    delete index[path]
    files.delete(path)
    if (dirs.delete(path)) for (const child of children.get(path) ?? []) forget(child)
  }
  async function visit(path: string, recursive: boolean) {
    const file = join(root, path), prior = previous[path]
    const info = await stamp(file, prior, !!prior?.fingerprint || !!mediaExtension(path))
    if (!info) return
    if (!full && prior?.key !== info.key) arrivals.add(info.key)
    record(path, info)
    if (info.content !== undefined) return
    recursive ||= dirty?.has(path) || prior?.key !== info.key
    if (recursive || listings.has(path)) {
      for (const item of await readdir(file, { withFileTypes: true })) {
        if (!item.isDirectory() && !item.isFile()) continue
        const child = path + '/' + item.name
        if (recursive || probes.has(child) || !previous[child] || item.isDirectory() !== (previous[child].content === undefined)) {
          await visit(child, recursive)
        } else reuse(child)
      }
    } else {
      for (const child of children.get(path) ?? []) {
        if (probes.has(child)) await visit(child, false)
        else reuse(child)
      }
    }
  }
  await visit('assets', full)
  // A destination-only move can leave the original in an unrelated cached
  // branch. Check that path before matching identities; hard links may coexist.
  if (arrivals.size) for (const [path, info] of Object.entries(previous)) {
    if (index[path] !== info || !arrivals.has(info.key)) continue
    forget(path)
    await visit(path, true)
  }
  return { dirs, files, index }
}
