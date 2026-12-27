import { randomUUID } from 'node:crypto'
import type { CreationEntity, CreationProject, Director, EntityRef, OpenProject, Variant } from '../../../shared/creation'
import { byId, strings } from '../assets/common'
import { applyEntityEdit, defaultVariant, effectiveLook, localType, mentions, withCustomFields } from '../entities'
import { entityFolder } from '../folders'
import { sources } from '../lanes'
import { applyTextEdit, readTextAsset, type TextWrite } from '../texts'
import { trackMarks } from '../timeline'

function remapFolders(project: CreationProject, folders: Map<string, string>) {
  const map = (id: string) => folders.get(id) ?? id
  const list = (ids: string[]) => [...new Set(ids.map(map))]
  for (const asset of project.assets) {
    if (asset.folderId) asset.folderId = map(asset.folderId)
    if (asset.links) asset.links = list(asset.links)
  }
  for (const entity of project.entities) if (entity.links) entity.links = list(entity.links)
  for (const item of project.folderLocations ?? []) item.parent = map(item.parent)
  for (const link of project.folderLinks ?? []) {
    link.id = map(link.id)
    link.parent = map(link.parent)
  }
  if (project.folderFavorites) project.folderFavorites = list(project.folderFavorites)
  if (project.library) {
    const { covers } = project.library
    for (const [from, to] of folders) if (covers[from]) {
      covers[to] ??= covers[from]
      delete covers[from]
    }
  }
}

// Resolve inline labels against the old cast before replacing its IDs. Jobs keep their frozen inputs.
async function rewrite(open: OpenProject, target: CreationEntity, mapped: Map<string, Variant>, texts?: TextWrite[]) {
  const { project } = open
  const lookup = (ref: EntityRef) => mapped.get(entityFolder(ref.entityId, ref.variantId))
  const replace = (ref: EntityRef) => {
    const variant = lookup(ref)
    if (variant) { ref.entityId = target.id; ref.variantId = variant.id }
  }
  function inline(text: string, entities?: EntityRef[], ...parents: Director['entities'][]) {
    if (!text.includes('@')) return text
    // A remapped cast can capture the target's bare name or displace its inherited look.
    const scope = [entities, ...parents].find(group => group?.some(ref => ref.entityId === target.id || lookup(ref)))
    const pinTarget = scope?.some(lookup)
    // Resolve each mention independently, leaving unrelated @ words and asset tokens verbatim.
    return text.replace(/@【[^【】\n]*】|(?<![\w@])@(?:〔[^〔〕\n]*〕|[^@\s][^@\n]*)/gu, part => {
      if (part.startsWith('@【')) return part
      let changed = false
      try {
        const result = mentions(project, { prompt: part, entities, parents, materialTags: true }, () => {}, ref => {
          const pin = pinTarget && ref.entityId === target.id && !part.startsWith('@〔')
          if (pin && !ref.variantId) {
            changed = true
            return `@〔${target.name}#${target.id}〕`
          }
          const variant = pin ? target.variants.find(v => v.id === ref.variantId) : lookup(ref)
          if (!variant) return ''
          changed = true
          return `@〔${target.name}·${variant.name}#${target.id}/${variant.id}〕`
        })
        return changed ? result : part
      } catch { return part }
    })
  }
  function fields(item: Pick<Director, 'fields'>, cast?: EntityRef[], ...parents: Director['entities'][]) {
    if (item.fields) for (const [key, text] of Object.entries(item.fields)) item.fields[key] = inline(text, cast, ...parents)
  }
  function direction(item: Director, ...parents: Director['entities'][]) {
    item.prompt = inline(item.prompt, item.entities, ...parents)
    fields(item, item.entities, ...parents)
  }
  for (const node of project.nodes ?? []) node.prompt = inline(node.prompt)
  for (const sequence of project.sequences) {
    for (const template of sequence.directorTemplates ?? []) fields(template)
    for (const track of sources(sequence)) {
      const { shots, frames, cues } = trackMarks(track)
      const cast = track.director?.entities
      if (track.director) direction(track.director)
      for (const shot of shots) direction(shot, cast)
      let next = 0, shotCast: Director['entities']
      for (const frame of frames) {
        while (next < shots.length) {
          const shot = shots[next]
          if ((shot.start === 0 ? track.headTrim?.opening ?? 0 : shot.start) > frame.at) break
          shotCast = shot.entities
          next++
        }
        direction(frame, shotCast, cast)
      }
      for (const cue of cues) {
        const local = cue.entity && [cue.entity], parent = !local && cast?.length === 1 ? cast : undefined
        cue.text = inline(cue.text, local, parent)
        fields(cue, local, parent)
      }
      for (const item of [track.director, ...shots, ...frames]) item?.entities?.forEach(replace)
      for (const cue of cues) if (cue.entity) replace(cue.entity)
    }
  }
  const textIds: string[] = []
  for (const asset of project.assets) if (asset.kind === 'text') {
    const doc = await readTextAsset(open, asset.id)
    const content = inline(doc.content)
    if (content === doc.content) continue
    if (!texts) throw new Error('请在工程文本事务内合并实体')
    await applyTextEdit(open, 'text.save', { assetId: asset.id, base: doc.hash, content }, texts)
    textIds.push(asset.id)
  }
  return textIds
}

export async function mergeEntities(open: OpenProject, args: Record<string, unknown>, texts?: TextWrite[]) {
  const { project } = open
  const entities = byId(project.entities)
  const ids = new Set(strings(args.sourceIds ?? args.ids ?? [args.sourceId]))
  const target = structuredClone(entities.get(String(args.targetId ?? ids.values().next().value)))
  ids.delete(target.id)
  if (!ids.size) throw new Error('请选择目标实体及至少一个来源实体')
  const sources = [...ids].map(entities.get)
  const types = byId(project.types).index
  const definitions = (e: CreationEntity) => withCustomFields(types.get(e.typeId) ?? localType, e).fields
  const fields = new Map(definitions(target).map(field => [field.name, field]))
  // Materialize legacy inheritance before appending independent source settings.
  if (!target.variantMode) target.variants = target.variants.map(v => ({ ...effectiveLook(target, v), id: v.id, name: v.name }))
  if (target.variantMode !== 'only' || !target.variants.length) {
    target.variantMode = 'independent'
    target.baseName ??= '变体 1'
  }
  const used = new Set(target.variants.map(v => v.name))
  if (target.baseName) used.add(target.baseName)
  const mapped = new Map<string, Variant>(), folders = new Map<string, string>()
  const mappings: { from: EntityRef; to: EntityRef }[] = []
  for (const source of sources) {
    target.tags = [...new Set([...target.tags ?? [], ...source.tags ?? []])]
    target.links = [...new Set([...target.links ?? [], ...source.links ?? []])]
    for (const field of definitions(source)) {
      const previous = fields.get(field.name)
      if (!previous) {
        fields.set(field.name, field)
        ;(target.customFields ??= []).push(field)
      } else if (field.kind !== previous.kind || JSON.stringify(field.options) !== JSON.stringify(previous.options)) {
        throw new Error(`请先统一属性定义：${field.name}`)
      }
    }
    const only = source.variantMode === 'only' && source.variants.length
    const display = defaultVariant(source)
    for (const variant of only ? source.variants : [undefined, ...source.variants]) {
      const label = variant?.name ?? source.baseName ?? source.name
      let name = label
      for (let n = 2; used.has(name); n++) name = `${label} ${n}`
      used.add(name)
      const { description, voice, values, coverId, assetIds } = effectiveLook(source, variant)
      const look = { id: randomUUID(), name, description, voice, values, coverId, assetIds }
      target.variants.push(look)
      const key = entityFolder(source.id, variant?.id)
      const to = { entityId: target.id, variantId: look.id }
      mapped.set(key, look)
      folders.set(key, entityFolder(target.id, look.id))
      mappings.push({ from: { entityId: source.id, variantId: variant?.id }, to })
      if (display && display === variant) {
        mapped.set(entityFolder(source.id), look)
        mappings.push({ from: { entityId: source.id }, to })
      }
    }
    folders.set('group:entity:' + source.id, 'group:entity:' + target.id)
  }
  const textIds = await rewrite(open, target, mapped, texts)
  const outgoing = [target, ...sources].flatMap(e => e.relations ?? [])
  if (outgoing.length) target.relations = outgoing.filter(r => r.entityId !== target.id && !ids.has(r.entityId))
  for (const entity of project.entities) {
    if (entity.id === target.id || ids.has(entity.id) || !entity.relations?.some(r => ids.has(r.entityId))) continue
    entity.relations = entity.relations.map(r => ids.has(r.entityId) ? { ...r, entityId: target.id } : r)
  }
  applyEntityEdit(project, 'entities.save', { entity: target })
  for (const id of ids) applyEntityEdit(project, 'entities.remove', { id })
  remapFolders(project, folders)
  return { targetId: target.id, mappings, textIds }
}
