import { randomUUID } from 'node:crypto'
import { constants } from 'node:fs'
import { copyFile, link, mkdir, readdir, realpath, rmdir, unlink } from 'node:fs/promises'
import { basename, dirname, extname, join } from 'node:path'
import type { Asset, CreationProject, OpenProject } from '../../../shared/creation'
import { assetDestination, assetDirectories, diskKey, diskName, placeAsset, primary } from '../folders'
import { textFormat } from '../text-format'

export async function assetRoot(entry: OpenProject['entry'], paths: string[], directories = false) {
  const root = await realpath(dirname(entry.file))
  for (const path of paths) {
    if (!path.startsWith('assets/') || path.split('/').some(part => !part || part === '.' || part === '..' || part.includes('\\'))) {
      throw new Error('请选择工程 assets 目录内的素材文件')
    }
  }
  for (const dir of new Set(directories ? paths : paths.map(dirname))) {
    const directory = join(root, dir)
    if (await realpath(directory) !== directory) throw new Error('请选择工程 assets 目录内的素材文件')
  }
  return root
}

export type Copy = (file: string, folder?: string, title?: string) => Promise<string>

// Each import and relink gets new storage. Older revisions can still resolve their original files.
export async function withCopies<T>(root: string, work: (copy: Copy) => Promise<T>): Promise<T> {
  const created: string[] = []
  const folders = new Set<string>()
  await mkdir(root, { recursive: true })
  root = await realpath(root)
  try {
    return await work(async (file, folder = 'assets', title) => {
      if (!folders.has(folder)) {
        await ensureDirectory(root, folder)
        folders.add(folder)
      }
      const ext = extname(file)
      const stem = folder === 'Cache' ? randomUUID() : title ?? basename(file, ext)
      for (let i = 1; ; i++) {
        const path = `${folder}/${stem}${i === 1 ? '' : ` (${i})`}${ext}`
        const destination = join(root, path)
        try { await copyFile(file, destination, constants.COPYFILE_EXCL) }
        catch (error) {
          if ((error as NodeJS.ErrnoException).code === 'EEXIST') continue
          throw error
        }
        created.push(destination)
        return path
      }
    })
  } catch (error) {
    await Promise.allSettled(created.map(file => unlink(file)))
    throw error
  }
}

export function independentCopy(original: Asset, id: string, path: string, folder: ReturnType<typeof assetDestination>) {
  const asset = { ...original, id, previewKey: randomUUID(), path, name: basename(path), updatedAt: Date.now() }
  if (asset.thumbnail === original.path) asset.thumbnail = path
  delete asset.links
  placeAsset(asset, folder)
  return asset
}

export type AssetRename = { id: string; from: string; to: string }

async function ensureDirectory(root: string, folder: string) {
  let directory = root
  for (const part of folder.split('/')) {
    directory = join(directory, part)
    await mkdir(directory, { recursive: true })
    if (await realpath(directory) !== directory) throw new Error('请选择工程内的素材目录')
  }
}

export async function createDirectories(root: string, paths: Iterable<string>) {
  root = await realpath(root)
  for (const folder of paths) await ensureDirectory(root, folder)
}

export function updatePaths(project: CreationProject, changes: Map<string, string>) {
  const update = (asset: Asset) => {
    const to = changes.get(asset.path)
    if (!to) return
    asset.previewKey ??= asset.path
    if (asset.thumbnail === asset.path) asset.thumbnail = to
    asset.path = to
    asset.name = basename(to)
    if (asset.kind === 'text') {
      const format = textFormat(to)
      if (format) asset.textFormat = format
      else delete asset.textFormat
    }
  }
  project.assets.forEach(update)
  for (const job of project.jobs) job.references?.forEach(update)
}

export function availableName(name: string, used: Set<string>) {
  name = diskName(name)
  const ext = extname(name), stem = basename(name, ext)
  let next = name
  for (let i = 2; used.has(diskKey(next)); i++) next = `${stem} (${i})${ext}`
  used.add(diskKey(next))
  return next
}

// Plan directory changes in the same history step as explicit file renames.
export async function syncAssetTree(current: OpenProject, project: CreationProject, moves: AssetRename[],
  publish: () => Promise<void>) {
  const root = dirname(current.entry.file)
  const before = assetDirectories(current.project), after = assetDirectories(project)
  const oldDirs = new Set(before.values()), dirs = new Set(after.values())
  const added = [...dirs].filter(dir => !oldDirs.has(dir))
  const removed = [...oldDirs].filter(dir => !dirs.has(dir))
  const prior = new Map(current.project.assets.map(a => [a.id, a]))
  const changes = new Set<string>()
  const names = new Map<string, Set<string>>()
  const pending = new Set(moves.map(m => m.to))
  const cleanup = async (paths: string[]) => {
    // Only retire empty directories. Untracked files stay in place.
    for (const dir of paths.sort().reverse()) await rmdir(join(root, dir)).catch(() => {})
  }
  try {
    if (added.length) await createDirectories(root, added)
    for (const asset of project.assets) {
      const dir = after.get(primary(asset))!
      if (!asset.path.startsWith('assets/') || dirname(asset.path) === dir || changes.has(asset.path)) continue
      const old = prior.get(asset.id)
      if (old && before.get(primary(old)) === dir && old.path === asset.path) continue
      let used = names.get(dir)
      if (!used) {
        await createDirectories(root, [dir])
        used = new Set((await readdir(join(root, dir))).map(diskKey))
        for (const to of pending) if (dirname(to) === dir) used.add(diskKey(basename(to)))
        names.set(dir, used)
      }
      const to = dir + '/' + availableName(basename(asset.path), used)
      moves.push({ id: asset.id, from: asset.path, to })
      changes.add(asset.path)
    }
    if (moves.length) updatePaths(project, new Map(moves.map(m => [m.from, m.to])))
    await publish()
  } catch (error) {
    await cleanup(added)
    throw error
  }
  await cleanup(removed)
}

// Publish without replacing a different original. Reverse completed moves if the
// project entry fails to publish, including during undo and redo.
export async function withAssetRenames(entry: OpenProject['entry'], moves: AssetRename[], publish?: () => Promise<void>) {
  if (!moves.length) return publish?.()
  const root = await assetRoot(entry, moves.flatMap(m => [m.from, m.to]))
  return withFileMoves(async move => {
    for (const item of moves) await move(join(root, item.from), join(root, item.to))
    await publish?.()
  })
}

// Local history and the project can reside on separate volumes.
export async function withFileMoves<T>(work: (move: (from: string, to: string) => Promise<void>) => Promise<T>): Promise<T> {
  async function move(source: string, target: string) {
    try { await link(source, target) }
    catch (error) {
      const code = (error as NodeJS.ErrnoException).code
      if (code === 'EEXIST') throw new Error(`已有同名文件：${basename(target)}`)
      if (code !== 'EXDEV') throw error
      await copyFile(source, target, constants.COPYFILE_EXCL)
    }
    try { await unlink(source) }
    catch (error) { await unlink(target); throw error }
  }
  const completed: { from: string; to: string }[] = []
  try {
    return await work(async (from, to) => {
      await move(from, to)
      completed.push({ from, to })
    })
  } catch (error) {
    for (const { from, to } of completed.reverse()) await move(to, from)
    throw error
  }
}

export async function renameOriginal({ entry, project }: OpenProject, asset: Asset, name: string, pending?: AssetRename[]) {
  if (!name || name === '.' || name === '..' || /[/\\]/.test(name)) throw new Error('请填写文件名，不含目录')
  const from = asset.path
  if (!extname(name)) name += extname(from)
  if (asset.kind === 'text') {
    const format = textFormat(name)
    if (!format) throw new Error('请使用支持的文本扩展名')
    asset.textFormat = format
  }
  const to = `${dirname(from)}/${name}`
  if (from === to) return
  const move = { id: asset.id, from, to }
  if (pending) pending.push(move)
  else await withAssetRenames(entry, [move])
  updatePaths(project, new Map([[from, to]]))
}
