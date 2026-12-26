import { constants } from 'node:fs'
import { copyFile, lstat, mkdir, mkdtemp, readdir, rename, rm } from 'node:fs/promises'
import { basename, dirname, join } from 'node:path'
import type { OpenProject } from '../../shared/creation'
import { assetRoot } from './assets/files'

// Keep one independently readable snapshot per saved revision, outside the watched asset tree.
export async function backupProject(directory: string, { entry, project }: OpenProject, key: string, limit: number) {
  if (!limit) return
  const root = join(directory, 'backups', `project-${encodeURIComponent(entry.id)}`)
  await mkdir(root, { recursive: true })
  const versions = (await readdir(root, { withFileTypes: true }))
    .filter(item => item.isDirectory() && /^\d+-\d+-\d+$/.test(item.name)).map(item => item.name)
  if (!versions.some(name => name.endsWith(`-${key}`))) {
    const stage = await mkdtemp(join(root, '.saving-'))
    try {
      await copyFile(entry.file, join(stage, basename(entry.file)))
      for (const asset of project.assets) {
        if (asset.kind !== 'text') continue
        try {
          const source = join(await assetRoot(entry, [asset.path]), asset.path)
          if (!(await lstat(source)).isFile()) continue
          const target = join(stage, asset.path)
          await mkdir(dirname(target), { recursive: true })
          await copyFile(source, target, constants.COPYFILE_FICLONE)
        } catch (error) {
          // Disk reconciliation can commit a text file's external removal.
          if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
        }
      }
      const name = `${Date.now()}-${key}`
      await rename(stage, join(root, name))
      versions.push(name)
    } catch (error) {
      await rm(stage, { recursive: true, force: true })
      throw error
    }
  }
  versions.sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))
  for (const name of versions.slice(limit)) await rm(join(root, name), { recursive: true, force: true })
}
