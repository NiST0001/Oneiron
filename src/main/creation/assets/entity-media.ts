import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import type { Asset, CreationEntity, CreationProject, OpenProject } from '../../../shared/creation'
import { withCustomFields } from '../entities'
import { assetLayout, entityFolder, placeAsset, primary } from '../folders'
import { byId } from './common'
import { assetRoot, type Copy, independentCopy } from './files'
import { lookMedia } from './references'

// One-time adoption of files copied into a look before automatic references existed.
export function adoptLegacyCopies(project: CreationProject) {
  if (project.entityMediaRead || !project.entities.length) return
  for (const entity of project.entities) {
    const type = project.types.find(t => t.id === entity.typeId)
    for (const look of [entity, ...entity.variants]) {
      const folder = entityFolder(entity.id, look === entity ? '' : look.id)
      const used = new Set<string>()
      lookMedia(project, structuredClone(look), type && withCustomFields(type, entity), key => {
        used.add(key)
        return key
      }, 'keep')
      appendEntityCopies(project, folder, project.assets.filter(a => primary(a) === folder && !used.has(a.id)))
    }
  }
  project.entityMediaRead = true
}

export function appendEntityCopies(project: CreationProject, folder: string, added: Asset[]) {
  if (!added.length) return
  for (const entity of project.entities) {
    for (const look of [entity, ...entity.variants]) {
      if (folder !== entityFolder(entity.id, look === entity ? '' : look.id)) continue
      // Match the editor's first explicit addition to a previously inherited list.
      look.assetIds = [...new Set([...(look.assetIds ?? (entity.variantMode ? [] : entity.assetIds)), ...added.map(a => a.id)])]
      entity.updatedAt = Date.now()
      return
    }
  }
}

// Only explicit media belong to this look. Sparse variants keep inheriting the base.
export async function ownEntityMedia(open: OpenProject, entities: CreationEntity[], copy: Copy, imports?: string[]) {
  const { project, entry } = open
  const { directories, folders } = assetLayout(project)
  const assets = byId(project.assets).index
  const types = byId(project.types).index
  const fresh = new Set(imports)
  for (const entity of entities) {
    for (const variant of entity.variantMode === 'only' ? entity.variants : [undefined, ...entity.variants]) {
      const id = entityFolder(entity.id, variant?.id)
      const destination = { id, path: folders.get(id)! }
      const pending = new Map<Asset, string>()
      const type = types.get(entity.typeId)
      lookMedia(project, variant ?? entity, type && withCustomFields(type, entity), key => {
        const source = assets.get(key)
        if (!source || primary(source) === id) return key
        if (fresh.delete(key)) {
          placeAsset(source, destination)
          return key
        }
        if (!pending.has(source)) pending.set(source, randomUUID())
        return pending.get(source)!
      }, imports ? 'remove' : 'keep')
      if (!pending.size) continue
      const root = await assetRoot(entry, [...pending.keys()].map(asset => asset.path))
      for (const [source, key] of pending) {
        const path = await copy(join(root, source.path), directories.get(id))
        const asset = independentCopy(source, key, path, destination)
        delete asset.jobId
        project.assets.push(asset)
      }
    }
  }
}
