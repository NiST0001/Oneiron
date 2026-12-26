import { readdir, rmdir, unlink } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { isDeepStrictEqual } from 'node:util'
import type { OpenProject } from '../../../shared/creation'
import { assetDirectories, folderBranch, forgetFolders, primary } from '../folders'
import { strings, byId } from './common'
import { assetRoot } from './files'

// Delete registered originals and pinned uploads, leaving unrelated files in imported directories alone.
export async function removeProjectMedia({ entry, project }: OpenProject) {
  const media = [...project.assets, ...project.jobs.flatMap(job => job.references ?? [])]
  const paths = new Set(media.map(a => a.path).filter(path => path.startsWith('assets/')))
  for (const path of paths) {
    try {
      const root = await assetRoot(entry, [path])
      await unlink(join(root, path))
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
    }
  }
  const dirs = new Set([...assetDirectories(project).values(), ...Array.from(paths, dirname)])
  for (const dir of [...dirs]) {
    for (let parent = dirname(dir); parent.startsWith('assets/'); parent = dirname(parent)) dirs.add(parent)
  }
  for (const dir of [...dirs].sort().reverse()) await rmdir(join(dirname(entry.file), dir)).catch(() => {})
}

// Only unlink entries in this project's own assets tree. A package may
// contain multiple library entries sharing one physical original.
export async function deleteAssets({ entry, project }: OpenProject, ids: unknown,
  remove: (file: string, path: string) => Promise<void> = unlink) {
  const selected = strings(ids).map(byId(project.assets).get)
  const root = await assetRoot(entry, selected.map(a => a.path))
  const paths = new Set(selected.map(a => a.path))
  const removed = new Set<string>()
  const errors: string[] = []
  for (const path of paths) {
    try { await remove(join(root, path), path) }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') {
        errors.push(String(error))
        continue
      }
    }
    removed.add(path)
  }
  if (!removed.size) throw new Error(errors.join('；') || '请选择素材')
  const deleted = project.deletedAssets ??= []
  project.assets = project.assets.filter(asset => {
    if (!removed.has(asset.path)) return true
    const { id, name, path, jobId } = asset
    deleted.push({ id, name, path, jobId })
    return false
  })
  return errors.length ? '部分文件删除失败：' + errors.join('；') : undefined
}

// Scan actual entries, including hidden files. A symlink is an entry, never a subtree.
export async function folderDeletion(open: OpenProject, id: string, preview: boolean, confirmed: unknown) {
  const { entry, project } = open
  const { branch, layout } = folderBranch(project, id)
  const path = layout.directories.get(id)!
  const originals = project.assets.filter(a => branch.has(primary(a)))
  const known = new Set(originals.map(a => a.path))
  const registered = new Set(layout.directories.values())
  const manifests = new Set(project.entities.filter(e => branch.has('group:entity:' + e.id))
    .map(e => layout.directories.get('group:entity:' + e.id) + '/entity.json'))
  const extra: string[] = [], files: string[] = [], dirs: string[] = []
  const root = await assetRoot(entry, [path], true)
  async function scan(dir: string) {
    for (const item of await readdir(join(root, dir), { withFileTypes: true })) {
      const child = dir + '/' + item.name
      if (item.isDirectory()) {
        if (!registered.has(child)) extra.push(child + '/')
        await scan(child)
      } else if (!known.has(child)) {
        if (!manifests.has(child)) files.push(child)
        extra.push(child)
      }
    }
    dirs.push(dir)
  }
  await scan(path)
  extra.sort()
  if (preview) return { extra }
  if (!isDeepStrictEqual(confirmed, extra)) throw new Error('文件夹内容已变化，请重新确认删除')
  const notice = originals.length ? await deleteAssets(open, originals.map(a => a.id)) : undefined
  if (notice) return { notice }
  try {
    for (const file of files) await unlink(join(root, file))
    for (const dir of dirs) if (![...manifests].some(file => file.startsWith(dir + '/'))) await rmdir(join(root, dir))
  } catch (error) {
    return { notice: '文件夹未完全删除：' + String(error) }
  }
  project.entities = project.entities.filter(e => !branch.has('group:entity:' + e.id))
  forgetFolders(project, branch)
  return {}
}
