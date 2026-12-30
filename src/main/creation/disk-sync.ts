import { randomUUID } from 'node:crypto'
import { match, sameContent, stable, type DiskIndex } from './disk-identity'
import { scan } from './disk-scan'
import { dirname, join, posix } from 'node:path'
import { isDeepStrictEqual as equal } from 'node:util'
import type { Asset, CreationEntity, OpenProject } from '../../shared/creation'
import { adoptLegacyCopies, appendEntityCopies, createDirectories, updatePaths } from './assets'
import { assetLayout, entityFolder, forgetFolders, placeAsset, primary, clipOutput, nodeOutput } from './folders'
import { entityFiles, importEntity, readEntityFile, remapEntity, type EntityFile } from './entity-files'
import { migrateEntityTypes } from './entities'
import { ai, sources } from './lanes'

export async function reconcileDisk({ entry, project }: OpenProject, previous: DiskIndex, dirty?: ReadonlySet<string>) {
  const { describeMedia, mediaExtension } = await import('./media')
  const root = dirname(entry.file)
  const { dirs, files, index } = await scan(root, previous, dirty)
  const find = match(previous, index)
  // Do not retire the source of a copy-and-delete while its destination is
  // still being written. Retry the same batch with the original identity map.
  const manifest = (path: string) => /^assets\/实体\/(?:[^/]+\/)+entity\.json$/.test(path)
  for (const path of files) {
    if (!mediaExtension(path) || manifest(path) || index[path] === previous[path]) continue
    if (!await stable(join(root, path), index[path])) return { retry: true } as const
  }
  const old = assetLayout(project)
  const errors: string[] = []
  const oldFiles = entityFiles(project, old.directories)
  const incoming = new Map<string, EntityFile>()
  for (const path of files) {
    if (!manifest(path)) continue
    try {
      const cached = oldFiles.get(path)
      const data = cached && previous[path] && equal(previous[path], index[path]) ? cached : await readEntityFile(join(root, path))
      if (data) incoming.set(path, data)
    } catch (error) {
      delete index[path]
      errors.push(String(error))
    }
  }
  const observed = new Map(incoming)
  const imported = new Map<CreationEntity, [string, EntityFile]>()
  const pending = new Set<string>()
  const homes = new Map<CreationEntity, string>()
  project.entities = project.entities.filter(entity => {
    const original = old.directories.get('group:entity:' + entity.id)!
    const moved = find(original)
    const path = (moved && dirs.has(moved) ? moved : original) + '/entity.json'
    const file = incoming.get(path)
    if (!file && !dirs.has(original) && previous[original]) return false
    if (file) {
      incoming.delete(path)
      if (!equal(file.entity, oldFiles.get(original + '/entity.json')?.entity)) {
        const { id, typeId, links } = entity
        const next = structuredClone(file.entity)
        for (const key of Object.keys(entity)) Reflect.deleteProperty(entity, key)
        Object.assign(entity, next, { id, typeId }, links ? { links } : {})
      }
    }
    if (moved && moved !== original) entity.name = posix.basename(moved)
    homes.set(entity, posix.dirname(posix.dirname(path)))
    entity.variants = entity.variants.filter(variant => {
      const dir = old.directories.get(entityFolder(entity.id, variant.id))
      if (!dir) return true
      const actual = find(dir) ?? (file && posix.dirname(path) + '/' + file.directories[variant.id])
      if (!actual || !dirs.has(actual)) return !previous[dir]
      if (posix.basename(actual) !== posix.basename(dir)) variant.name = posix.basename(actual)
      return true
    })
    if (entity.displayVariantId && !entity.variants.some(v => v.id === entity.displayVariantId)) delete entity.displayVariantId
    if (entity.variantMode === 'only') return true
    const base = old.directories.get(entityFolder(entity.id))!
    const actual = find(base)
    if (actual && posix.basename(actual) !== posix.basename(base)) entity.baseName = posix.basename(actual)
    else if (!actual && previous[base] && !dirs.has(posix.dirname(path) + '/' + file?.directories[''])) {
      entity.values = {}; entity.description = ''; entity.assetIds = []; delete entity.excludedFields
      delete entity.coverId; delete entity.voice; delete entity.baseName
      if (entity.variantMode) entity.variantMode = 'only'
    }
    return true
  })
  adoptLegacyCopies(project)
  for (const [path, file] of incoming) {
    // A directory copy can span several watch deliveries. Keep the original
    // mapping intact until its media can all be remapped in the same revision.
    const dir = posix.dirname(path)
    if (file.media.some(item => !files.has(dir + '/' + item.file))) {
      errors.push(dir + '：实体目录中的素材尚未齐全')
      pending.add(dir)
      continue
    }
    const entity = importEntity(project, file, path)
    imported.set(entity, [dir, file])
    homes.set(entity, posix.dirname(dir))
  }

  // The timeline and graph own their directories even when the directory was removed.
  function rename(id: string, item: { name?: string }) {
    const path = old.directories.get(id)
    const actual = path && find(path)
    if (path && actual && posix.basename(path) !== posix.basename(actual)) item.name = posix.basename(actual)
  }
  for (const sequence of project.sequences) {
    rename('group:video:' + sequence.id, sequence)
    for (const clip of sources(sequence).filter(ai)) rename(clipOutput(sequence.id, clip.id), clip)
  }
  for (const canvas of project.nodeCanvases ?? []) rename('group:canvas:' + canvas.id, canvas)
  for (const node of project.nodes ?? []) rename(nodeOutput(node.id), node)

  const retired = new Set(project.retiredEntityPaths?.filter(path => files.has(path) &&
    (!previous[path] || previous[path].key === index[path].key && sameContent(previous[path], index[path]))))
  if (project.retiredEntityPaths && retired.size !== project.retiredEntityPaths.length) project.retiredEntityPaths = [...retired]
  const hidden = new Set<string>()
  for (const path of retired) {
    for (let dir = posix.dirname(path); dir !== 'assets' && dir !== '.' && dir !== '/'; dir = posix.dirname(dir)) hidden.add(dir)
  }
  const paths = new Map<string, string>()
  const missing = new Set<string>()
  for (const [id, path] of old.directories) {
    if (!id.startsWith('folder:') || id === 'folder:') continue
    const target = find(path)
    if (target && dirs.has(target)) paths.set(target, id)
    else if (previous[path]) missing.add(id)
  }
  const locations = new Map(project.folderLocations?.map(item => [item.id, item]))
  function home(path: string): string {
    if (path === 'assets/实体') return 'entity:'
    const parent = home(posix.dirname(path))
    let id = paths.get(path)
    if (!id) {
      const key = randomUUID()
      ;(project.libraryFolders ??= []).push(key)
      id = 'folder:' + key
      paths.set(path, id)
    }
    locations.set(id, { id, parent, name: posix.basename(path) })
    return id
  }
  if (project.entityTags) {
    for (const [entity, path] of homes) {
      if (path === 'assets/实体') delete entity.folderId
      else if (path.startsWith('assets/实体/')) entity.folderId = home(path)
    }
    if (locations.size) project.folderLocations = [...locations.values()]
  }
  const layout = assetLayout(project)
  const destinations = new Map<string, string>()
  for (const [id, path] of layout.directories) {
    if (id !== 'folder:' && id.startsWith('folder:')) continue
    destinations.set(path, id)
  }
  // If the files arrived before entity.json, promote the temporary ordinary
  // directories and reassign their originals instead of creating duplicate cards.
  for (const [path, id] of paths) if (destinations.has(path)) missing.add(id)
  if (missing.size) forgetFolders(project, missing)
  for (const id of missing) locations.delete(id)
  for (const path of dirs) {
    if (destinations.has(path) || pending.has(path) || hidden.has(path) && !paths.has(path)) continue
    const parent = destinations.get(posix.dirname(path))
    if (!parent) continue
    const name = posix.basename(path)
    let id = paths.get(path)
    if (!id) {
      const key = randomUUID()
      ;(project.libraryFolders ??= []).push(key)
      id = 'folder:' + key
    }
    destinations.set(path, id)
    if (old.directories.get(id) !== path || (locations.get(id)?.parent ?? 'folder:') !== parent) {
      locations.set(id, { id, parent, name })
    }
  }
  if (locations.size) project.folderLocations = [...locations.values()]
  const changes = new Map<string, string>()
  const claimed = new Set([...retired, ...project.jobs.flatMap(job => job.references?.map(a => a.path) ?? [])])
  const portable = new Set([...imported.values()].flatMap(([dir, f]) => f.media.map(m => dir + '/' + m.file)))
  const adopt = (asset: Asset, path: string, added: boolean) => {
    const folder = destinations.get(posix.dirname(path))
    if (!folder) return
    const changed = primary(asset) !== folder
    if (changed || added) placeAsset(asset, { id: folder, path: posix.dirname(path).slice(7) })
    if ((added || changed) && folder.startsWith('entity:') && !portable.has(path)) appendEntityCopies(project, folder, [asset])
  }
  const live: Asset[] = []
  for (let asset of project.assets) {
    if (!asset.path.startsWith('assets/')) { live.push(asset); continue }
    const path = find(asset.path)
    if (!path || !files.has(path)) {
      if (!previous[asset.path]) { live.push(asset); continue }
      const { id, name, path: removed, jobId } = asset
      ;(project.deletedAssets ??= []).push({ id, name, path: removed, jobId })
      continue
    }
    claimed.add(path)
    if (asset.path !== path) changes.set(asset.path, path)
    if (previous[asset.path] && !sameContent(previous[asset.path], index[path])) {
      try {
        const media = await describeMedia(root, path)
        if (!await stable(join(root, path), index[path])) return { retry: true } as const
        const { id, name, tags, folder, folderId, links, jobId } = asset
        asset = { id, name, tags, folder, ...(folderId && { folderId }), ...(links && { links }), ...(jobId && { jobId }),
          path: asset.path, ...media, previewKey: randomUUID(), updatedAt: Date.now() }
      } catch (error) {
        errors.push(path + '：' + String(error))
        index[path] = previous[asset.path]
      }
    }
    if (asset.path !== path || missing.has(primary(asset))) adopt(asset, path, false)
    live.push(asset)
  }
  project.assets = live
  updatePaths(project, changes)
  for (const path of files) {
    if (claimed.has(path) || manifest(path) || !mediaExtension(path) || !destinations.has(posix.dirname(path))) continue
    try {
      const media = await describeMedia(root, path)
      if (media.kind === 'text' && !path.startsWith('assets/文本/')) continue
      const asset: Asset = { ...media, id: randomUUID(), previewKey: randomUUID(),
        name: posix.basename(path), path, tags: [], folder: '', updatedAt: Date.now() }
      if (!await stable(join(root, path), index[path])) return { retry: true } as const
      project.assets.push(asset)
      adopt(asset, path, true)
    } catch (error) { errors.push(path + '：' + String(error)) }
  }
  for (const [entity, [dir, file]] of imported) {
    if (file.media.some(item => !project.assets.some(a => a.path === dir + '/' + item.file))) {
      throw new Error(dir + '：' + errors.join('；'))
    }
    remapEntity(project, entity, file, dir)
  }
  migrateEntityTypes(project)
  const after = assetLayout(project)
  const absent = [...after.directories.values()].filter(path => !dirs.has(path))
  if (absent.length) await createDirectories(root, absent)
  return { index, errors, observed, retry: false } as const
}
