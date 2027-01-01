import { randomUUID } from 'node:crypto'
import { link, lstat, readFile, rename, unlink } from 'node:fs/promises'
import { dirname, join, posix } from 'node:path'
import { isDeepStrictEqual as equal } from 'node:util'
import { writeAtomicJson } from '../atomic-json-file'
import type { Asset, CreationEntity, CreationProject, EntityField, EntityLook, EntityType } from '../../shared/creation'
import { assetDirectories, entityFolder } from './folders'
import { localizeEntity } from './entities'
import { entityMedia } from './assets'

// The folder is portable on its own. Media paths are relative to this entity,
// never absolute paths or project-local links to other module directories.
export interface EntityFile {
  format: 'oneiron.entity/1'
  type: EntityType
  entity: CreationEntity
  directories: Record<string, string>
  media: { id: string; file: string; tags: string[] }[]
}

export function entityFiles(project: CreationProject, paths = assetDirectories(project)) {
  const files = new Map<string, EntityFile>()
  if (!project.entityFolders || !project.entities.length) return files
  const byRoot = new Map<string, EntityFile['media']>()
  for (const entity of project.entities) byRoot.set(paths.get('group:entity:' + entity.id)!, [])
  for (const asset of project.assets) {
    if (!asset.path.startsWith('assets/实体/')) continue
    let root = posix.dirname(asset.path)
    while (root.startsWith('assets/实体/') && !byRoot.has(root)) root = posix.dirname(root)
    byRoot.get(root)?.push({ id: asset.id, file: asset.path.slice(root.length + 1), tags: asset.tags })
  }
  const types = new Map(project.types.map(t => [t.id, t]))
  for (const source of project.entities) {
    const root = paths.get('group:entity:' + source.id)!
    const type = types.get(source.typeId)
    if (!type) continue
    const { links: _links, folderId: _folder, ...entity } = source
    const directories = Object.fromEntries([...(entity.variantMode === 'only' ? [] : ['']), ...entity.variants.map(v => v.id)].map(id =>
      [id, posix.basename(paths.get(entityFolder(entity.id, id))!)]))
    const media = byRoot.get(root) ?? []
    files.set(root + '/entity.json', { format: 'oneiron.entity/1', type, entity, directories, media })
  }
  return files
}

const named = (value: unknown) => typeof value === 'string' && !!value.trim()
const strings = (value: unknown) => Array.isArray(value) && value.every(item => typeof item === 'string')
const record = (value: unknown) => value !== null && typeof value === 'object' && !Array.isArray(value)

function validField(field: EntityField) {
  return named(field?.name) && (field.kind === 'choice' ? strings(field.options) && !!field.options?.length
    : ['text', 'longText', 'number', 'color', 'image', 'video', 'audio'].includes(field.kind))
}

function validEntityFile(value: EntityFile) {
  if (value?.format !== 'oneiron.entity/1') return false
  const { type, entity, directories, media } = value
  if (!named(type?.id) || !named(type.name) || !Array.isArray(type.fields) || !type.fields.every(validField)
    || !named(entity?.id) || !named(entity.name) || entity.typeId !== type.id || !Number.isFinite(entity.updatedAt)
    || entity.baseName !== undefined && typeof entity.baseName !== 'string'
    || entity.tags !== undefined && !strings(entity.tags)
    || entity.links !== undefined && !strings(entity.links)
    || entity.relations !== undefined && (!Array.isArray(entity.relations) || !entity.relations.every(ref =>
      named(ref?.entityId) && named(ref.label) && (ref.note === undefined || typeof ref.note === 'string')))
    || entity.customFields !== undefined && (!Array.isArray(entity.customFields) || !entity.customFields.every(validField))) return false
  const definitions = [...type.fields, ...entity.customFields ?? []]
  const fields = new Map(definitions.map(field => [field.name, field]))
  if (fields.size !== definitions.length) return false
  function look(item: Partial<EntityLook>) {
    return (item.description === undefined || typeof item.description === 'string')
      && (item.coverId === undefined || typeof item.coverId === 'string') && (item.voice === undefined || typeof item.voice === 'string')
      && (item.assetIds === undefined || strings(item.assetIds))
      && (item.values === undefined || record(item.values) && Object.entries(item.values).every(([key, value]) => {
        const field = fields.get(key)
        if (!field || field.kind === 'number') return field && Number.isFinite(value)
        return typeof value === 'string' && (field.kind !== 'choice' || !value || field.options?.includes(value))
      }))
  }
  return entity.description !== undefined && entity.assetIds !== undefined && entity.values !== undefined && look(entity)
    && Array.isArray(entity.variants) && entity.variants.every(v => named(v?.id) && typeof v.name === 'string' && look(v))
    && new Set(entity.variants.map(v => v.id)).size === entity.variants.length
    && record(directories) && (entity.variantMode === 'only' || named(directories[''])) && Object.values(directories).every(named)
    && Array.isArray(media) && media.every(item => named(item?.id) && named(item.file) && strings(item.tags))
}

export async function readEntityFile(file: string): Promise<EntityFile | undefined> {
  const text = await readFile(file, 'utf8').catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  if (text === undefined) return
  try {
    const value = JSON.parse(text)
    if (validEntityFile(value)) return value
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error
  }
  throw new Error(`实体文件格式无效：${file}，请修复后刷新工程`)
}

function conflict(file: string) {
  return new Error(`实体文件与外部更改冲突：${file}，请刷新工程后重试`)
}

// Claim the actual previous file before removing it. A competing save can win
// the vacant name, but neither publication nor rollback replaces that save.
async function change(file: string, old: EntityFile | undefined, value: EntityFile | undefined) {
  const temporary = join(dirname(file), `.entity.json.tmp-${randomUUID()}`)
  const prior = temporary + '.old'
  if (value && old) await writeAtomicJson(temporary, value)
  try {
    if (!old) {
      if (value) await writeAtomicJson(file, value, undefined, true)
      return
    }
    await rename(file, prior)
    try {
      if (!equal(await readEntityFile(prior), old)) throw conflict(file)
      if (value) await link(temporary, file)
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') await link(prior, file)
      await unlink(prior)
      throw error
    }
    await unlink(prior)
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code
    if (code === 'EEXIST' || code === 'ENOENT') throw conflict(file)
    throw error
  } finally {
    if (value && old) await unlink(temporary)
  }
}

export async function publishEntityFiles(root: string, before: CreationProject | undefined, project: CreationProject | undefined,
  publish: () => Promise<void>, missingOnly = false, observed?: Map<string, EntityFile>) {
  const previous = before ? entityFiles(before) : new Map<string, EntityFile>()
  const next = project ? entityFiles(project) : new Map<string, EntityFile>()
  const changes = []
  for (const path of new Set([...previous.keys(), ...next.keys()])) {
    const value = next.get(path)
    if (before && equal(previous.get(path), value)) continue
    const file = join(root, path)
    if (missingOnly) {
      // Scanning already reports unreadable files; backfill only absent entries.
      if (!value || observed?.has(path) || await lstat(file).catch(error => {
        if (error.code !== 'ENOENT') throw error
      })) continue
    }
    const old = missingOnly ? undefined : await readEntityFile(file)
    if (old && equal(old, value)) continue
    if (!equal(old, (observed ?? previous).get(path))) throw conflict(file)
    if (old || value) changes.push({ file, old, value })
  }
  const undo: (() => Promise<void>)[] = []
  try {
    for (const { file, old, value } of changes) {
      await change(file, old, value)
      undo.push(async () => {
        if (equal(await readEntityFile(file), value)) await change(file, value, old)
      })
    }
    await publish()
  } catch (error) {
    const results = await Promise.allSettled(undo.map(restore => restore()))
    const failures = results.flatMap(result => result.status === 'rejected' ? [result.reason] : [])
    if (failures.length) throw new AggregateError([error, ...failures], `${error}；实体文件回滚：${failures.join('；')}`)
    throw error
  }
}

export function importEntity(project: CreationProject, file: EntityFile, path: string) {
  const entity = structuredClone(file.entity)
  const type = project.types.find(t => t.name === file.type.name && equal(t.fields, file.type.fields))
  if (project.entityTags) localizeEntity(project, entity, file.type)
  else if (type) entity.typeId = type.id
  else {
    const id = project.types.some(t => t.id === file.type.id) ? randomUUID() : file.type.id
    project.types.push({ ...file.type, id })
    entity.typeId = id
  }
  if (project.entities.some(e => e.id === entity.id)) entity.id = randomUUID()
  entity.name = posix.basename(posix.dirname(path))
  delete entity.links
  project.entities.push(entity)
  return entity
}

export function remapEntity(project: CreationProject, entity: CreationEntity, file: EntityFile, root: string) {
  const byPath = new Map(project.assets.map(a => [a.path, a]))
  const ids = new Map<string, string>()
  const source: Asset[] = []
  for (const item of file.media) {
    const asset = byPath.get(root + '/' + item.file)
    if (!asset) continue
    ids.set(item.id, asset.id)
    asset.tags = item.tags
    source.push({ ...asset, id: item.id })
  }
  entityMedia({ ...project, assets: source }, entity, project.types.find(t => t.id === entity.typeId), id => ids.get(id) ?? id, 'keep')
}
