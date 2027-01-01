import { randomUUID } from 'node:crypto'
import { parse } from 'node:path'
import type { CreationEntity, EntityRef, OpenProject, Variant } from '../../shared/creation'
import { byId, strings } from './assets/common'
import { updateTags } from './assets/edits'
import { lookMedia } from './assets/references'
import { applyEntityEdit, effectiveLook, localType, withCustomFields } from './entities'
import { unusedEntityIds } from './project-reports'

type Args = Record<string, unknown>

function removeFields(entity: CreationEntity, args: Args) {
  const names = new Set(strings(args.names))
  const fields = entity.customFields ?? []
  if (!names.size) throw new Error('请提供要移除的自定义属性名称')
  for (const name of names) {
    if (!fields.some(field => field.name === name)) throw new Error(`找不到自定义属性：${name}`)
  }
  if (args.variantId === undefined) {
    if (args.restore) throw new Error('请指定要恢复属性的变体')
    entity.customFields = fields.filter(field => !names.has(field.name))
    for (const look of [entity, ...entity.variants]) {
      for (const name of names) delete look.values?.[name]
      look.excludedFields = look.excludedFields?.filter(name => !names.has(name))
    }
    return
  }
  const look = args.variantId === '' && entity.variantMode !== 'only'
    ? entity : byId(entity.variants).get(String(args.variantId))
  const excluded = new Set(look.excludedFields)
  for (const name of names) {
    if (args.restore) {
      excluded.delete(name)
      continue
    }
    // Freeze inherited values before removing them from a legacy first look.
    if (look === entity && !entity.variantMode && Object.hasOwn(entity.values, name)) {
      for (const variant of entity.variants) {
        if (!variant.excludedFields?.includes(name)) (variant.values ??= {})[name] ??= entity.values[name]
      }
    }
    delete look.values?.[name]
    excluded.add(name)
  }
  look.excludedFields = [...excluded]
}

function editVariants(entity: CreationEntity, args: Args) {
  const { get } = byId(entity.variants)
  const variant = () => get(String(args.variantId))
  switch (args.action) {
    case 'rename':
      if (args.variantId === '' && entity.variantMode !== 'only') entity.baseName = String(args.name ?? '')
      else variant().name = String(args.name ?? '')
      break
    case 'reorder': {
      const order = new Set(strings(args.variantIds))
      if (order.size !== entity.variants.length) throw new Error('请按新顺序提供全部变体 ID')
      entity.variants = [...order].map(get)
      break
    }
    case 'display': entity.displayVariantId = variant().id; break
    case 'copy': {
      const source = variant()
      entity.variants.push({ ...effectiveLook(entity, source), id: randomUUID(), name: String(args.name ?? `${source.name} 副本`) })
      break
    }
    case 'merge': {
      // Preserve original look IDs and their references. Earlier settings win conflicts.
      const selected = [...new Set(strings(args.variantIds))].map(get)
      if (selected.length < 2) throw new Error('请选择至少两个变体')
      const looks = selected.map(v => effectiveLook(entity, v))
      const merged: Variant = {
        id: randomUUID(), name: String(args.name ?? ''),
        description: [...new Set(looks.map(l => l.description).filter(Boolean))].join('\n'),
        assetIds: [...new Set(looks.flatMap(l => l.coverId ? [...l.assetIds ?? [], l.coverId] : l.assetIds ?? []))],
        coverId: looks.find(l => l.coverId)?.coverId, voice: looks.find(l => l.voice)?.voice,
        values: Object.fromEntries(looks.reverse().flatMap(l => Object.entries(l.values ?? {})))
      }
      entity.variants.push(merged)
      break
    }
    default: throw new Error('请选择变体操作：copy、merge、rename、reorder 或 display')
  }
}

// Called inside the same withCopies + projects.edit transaction as entities.save.
// Replacing changed entities lets the caller adopt each look's media once, after all edits.
export async function editEntities({ project }: OpenProject, op: string, args: Args) {
  if (op === 'entities.batch' && args.tagAction !== undefined) return updateTags(project, args, true)
  const assets = byId(project.assets)
  const save = (entity: Partial<CreationEntity>) => applyEntityEdit(project, 'entities.save', { entity }, assets.index)
  if (op === 'entities.fromAssets') {
    const names = strings(args.names ?? []), tags = strings(args.tags ?? [])
    const images = strings(args.assetIds).map(assets.get)
    if (!images.length || names.length && names.length !== images.length) throw new Error('请提供参考图片，名称与图片逐项对应')
    images.forEach((image, i) => {
      if (image.kind !== 'image') throw new Error(`请选择参考图片：${image.name}`)
      save({ name: names[i] ?? parse(image.name).name, typeId: args.typeId as string | undefined,
        folderId: args.folderId as string | undefined, tags, variantMode: 'only',
        variants: [{ id: randomUUID(), name: String(args.variantName ?? '变体 1'), coverId: image.id, assetIds: [image.id] }] })
    })
    return
  }
  const entities = byId(project.entities)
  if (op === 'entities.variants' || op === 'entities.removeFields') {
    const entity = structuredClone(entities.get(String(args.entityId)))
    if (op === 'entities.variants') editVariants(entity, args)
    else removeFields(entity, args)
    save(entity)
    return
  }
  if (op !== 'entities.batch') throw new Error(`未知实体操作：${op}`)
  const edits: Args[] = Array.isArray(args.edits) ? args.edits : strings(args.ids).map(id => ({ ...args, id }))
  if (!edits.length) throw new Error('请选择要编辑的实体')
  const changed = new Map<string, CreationEntity>()
  for (const edit of edits) {
    const id = String(edit.id)
    const source = changed.get(id) ?? entities.get(id)
    const patch = edit.patch as Partial<CreationEntity> | undefined
    const entity = { ...source, ...edit.variantId === undefined ? patch : {}, id }
    if (patch && edit.variantId !== undefined) {
      const variant = byId(source.variants).get(String(edit.variantId))
      const updated = { ...variant, ...patch, id: variant.id, values: { ...variant.values, ...patch.values } }
      entity.variants = source.variants.map(v => v === variant ? updated : v)
    } else if (patch?.values) entity.values = { ...source.values, ...patch.values }
    if (edit.folderId !== undefined) entity.folderId = String(edit.folderId)
    if (edit.addTags || edit.removeTags) {
      const tags = new Set(entity.tags)
      for (const tag of strings(edit.removeTags ?? [])) tags.delete(tag)
      for (const tag of strings(edit.addTags ?? [])) tags.add(tag)
      entity.tags = [...tags]
    }
    changed.set(id, entity)
  }
  for (const entity of changed.values()) save(entity)
}

export async function inspectEntities(open: OpenProject, args: Args) {
  const { project } = open
  const unreferenced = await unusedEntityIds(open)
  const assets = byId(project.assets).index, types = byId(project.types).index
  const selected = args.ids === undefined ? undefined : new Set(strings(args.ids))
  const names = new Map<string, string[]>()
  const missing: (EntityRef & { assetIds: string[]; reason: string })[] = []
  const unused: string[] = []
  for (const entity of project.entities) {
    const name = entity.name.trim().toLowerCase()
    const group = names.get(name) ?? []
    group.push(entity.id)
    names.set(name, group)
    if (selected && !selected.has(entity.id)) continue
    if (unreferenced.has(entity.id)) unused.push(entity.id)
    const type = withCustomFields(types.get(entity.typeId) ?? localType, entity)
    for (const variant of entity.variantMode === 'only' && entity.variants.length ? entity.variants : [undefined, ...entity.variants]) {
      const ref = { entityId: entity.id, ...(variant && { variantId: variant.id }) }
      const ids = new Set<string>()
      try {
        lookMedia(project, structuredClone(effectiveLook(entity, variant)), type, id => { ids.add(id); return id })
      } catch (error) {
        missing.push({ ...ref, reason: (error as Error).message, assetIds: [] })
        continue
      }
      const absent = [...ids].filter(id => !assets.has(id))
      if (!ids.size || absent.length) missing.push({ ...ref, reason: absent.length ? 'missingAsset' : 'noReference', assetIds: absent })
    }
  }
  const duplicates = [...names.values()].filter(ids => ids.length > 1 && (!selected || ids.some(id => selected.has(id))))
  return { projectId: project.id, revision: project.revision, duplicates, missing, unused }
}
