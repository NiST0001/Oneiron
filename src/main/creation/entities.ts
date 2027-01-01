import { randomUUID } from 'node:crypto'
import { assetFolders, assetLayout, setEntityFolder } from './folders'
import { sources, subject } from './lanes'
import { trackMarks } from './timeline'
import type {
  Asset, CreationEntity, CreationProject, EntityField, EntityLook, EntityRef, EntityType, GenerationInput, MediaKind
} from '../../shared/creation'

// Stable template IDs; each project gets its own editable definitions.
export function builtinTypes(): EntityType[] {
  return [
    { id: 'character', name: '角色', fields: [
      { name: '年龄', kind: 'number' }, { name: '外貌', kind: 'longText' }, { name: '服装', kind: 'text' },
      { name: '性格', kind: 'text' }, { name: '三视图', kind: 'image' }, { name: '声音样本', kind: 'audio' }
    ] },
    { id: 'prop', name: '道具', fields: [
      { name: '材质', kind: 'text' }, { name: '颜色', kind: 'color' }, { name: '用途', kind: 'text' }
    ] },
    { id: 'scene', name: '场景', fields: [
      { name: '地点', kind: 'text' }, { name: '时间', kind: 'text' }, { name: '光线', kind: 'longText' },
      { name: '环境音', kind: 'audio' }
    ] },
    { id: 'style', name: '风格', fields: [
      { name: '画风', kind: 'longText' }, { name: '主色', kind: 'color' }, { name: '运镜参考', kind: 'video' }
    ] }
  ]
}

export const localType: EntityType = { id: 'oneiron:entity', name: '实体', fields: [] }

// Old template IDs remain readable by saved requests. Each look now uses its
// own definitions; changing a tag never changes a field or its value.
export function localizeEntity(project: CreationProject, entity: CreationEntity, type: EntityType) {
  if (!project.types.some(t => t.id === localType.id)) project.types.push(localType)
  if (type.id !== localType.id) {
    entity.customFields = structuredClone([...type.fields, ...entity.customFields ?? []])
    entity.tags = [...new Set([type.name, ...entity.tags ?? []])]
    entity.typeId = localType.id
  }
  if (project.entityTags) project.entityTags = [...new Set([...project.entityTags, ...entity.tags ?? []])]
}

export function migrateEntityTypes(project: CreationProject) {
  if (project.entityTags) return
  const layout = assetLayout(project)
  const types = new Map(project.types.map(t => [t.id, t]))
  project.entityTags = []
  const remap = new Map<string, string>()
  for (const type of types.values()) {
    if (type.id === localType.id) continue
    const old = 'type:' + type.id
    const key = randomUUID(), id = 'folder:' + key
    remap.set(old, id)
    ;(project.libraryFolders ??= []).push(key)
    ;(project.folderLocations ??= []).push({ id, parent: 'entity:', name: layout.tree.find(t => t.id === old)!.name })
    project.entityTags.push(type.name)
  }
  for (const f of project.folderLocations ?? []) f.parent = remap.get(f.parent) ?? f.parent
  for (const link of project.folderLinks ?? []) {
    link.parent = remap.get(link.parent) ?? link.parent
    link.id = remap.get(link.id) ?? link.id
  }
  if (project.folderFavorites) project.folderFavorites = project.folderFavorites.map(id => remap.get(id) ?? id)
  for (const a of project.assets) if (a.folderId && remap.has(a.folderId)) a.folderId = remap.get(a.folderId)
  for (const entity of project.entities) {
    entity.folderId = remap.get('type:' + entity.typeId)
    localizeEntity(project, entity, types.get(entity.typeId)!)
  }
}

function required(value: unknown, label: string): string {
  if (typeof value !== 'string' || !value.trim()) throw new Error(`请填写${label}`)
  return value.trim()
}

function identity(source: { id?: string; name?: string }) {
  return { id: source.id ? required(source.id, 'ID') : randomUUID(), name: required(source.name, '名称') }
}

function template(source: EntityType): EntityType {
  const names = new Set<string>()
  const fields = source.fields.map(({ name, kind, options }): EntityField => {
    name = required(name, '字段名称')
    if (names.has(name)) throw new Error(`字段重名：${name}`)
    names.add(name)
    if (kind === 'choice') {
      if (!options?.length) throw new Error(`请填写「${name}」的选项`)
      return { name, kind, options: [...new Set(options.map(option => required(option, '选项')))] }
    }
    if (!['text', 'longText', 'number', 'color', 'image', 'video', 'audio'].includes(kind)) {
      throw new Error(`未知字段类型：${kind}`)
    }
    return { name, kind }
  })
  return { ...identity(source), fields }
}

function entityType(project: CreationProject, id: string): EntityType {
  const type = project.types.find(type => type.id === id)
  if (!type) throw new Error(`找不到实体类型：${id}`)
  return type
}

export function withCustomFields(type: EntityType, entity: CreationEntity): EntityType {
  return entity.customFields?.length ? { ...type, fields: [...type.fields, ...entity.customFields] } : type
}

function assetsById(project: CreationProject) {
  return new Map(project.assets.map(asset => [asset.id, asset]))
}

function asset(assets: Map<string, Asset>, id: string, kind?: MediaKind): Asset {
  const item = assets.get(id)
  if (!item) throw new Error(`找不到素材：${id}`)
  if (kind && item.kind !== kind) throw new Error(`素材「${item.name}」需要是 ${kind} 类型`)
  return item
}

function readLook(source: Partial<EntityLook>, type: EntityType, assets: Map<string, Asset>, pruneMissing = false): Partial<EntityLook> {
  const keep = (id: string) => !pruneMissing || assets.has(id)
  const look: Partial<EntityLook> = {}
  const excluded = new Set(source.excludedFields?.filter(name => type.fields.some(field => field.name === name)))
  if (excluded.size) look.excludedFields = [...excluded]
  if (source.description != null) {
    if (typeof source.description !== 'string') throw new Error('请填写实体描述文字')
    look.description = source.description
  }
  if (source.voice != null) look.voice = source.voice.trim()
  if (source.coverId != null && (!source.coverId || keep(source.coverId))) {
    look.coverId = source.coverId && asset(assets, source.coverId, 'image').id
  }
  if (source.assetIds != null) look.assetIds = [...new Set(source.assetIds.filter(keep).map(id => asset(assets, id).id))]
  if (source.values != null) {
    look.values = Object.fromEntries(Object.entries(source.values).flatMap(([name, value]) => {
      if (excluded.has(name)) return []
      const field = type.fields.find(field => field.name === name)
      if (!field) throw new Error(`「${type.name}」没有字段「${name}」`)
      if (field.kind === 'number' ? !Number.isFinite(value) : typeof value !== 'string') {
        throw new Error(`字段「${name}」的值类型有误`)
      }
      if (typeof value === 'string' && value) {
        if (field.kind === 'choice' && !field.options?.includes(value)) throw new Error(`「${name}」没有选项「${value}」`)
        if (field.kind === 'image' || field.kind === 'audio' || field.kind === 'video') {
          if (!keep(value)) return []
          asset(assets, value, field.kind)
        }
      }
      return [[name, value] as const]
    }))
  }
  return look
}

// Only live edits depend on the definitions. Already prepared jobs keep their own expanded input.
function checkTimelineRefs(project: CreationProject, entityId: string, remainingVariants?: Set<string>): void {
  for (const sequence of project.sequences) {
    for (const track of sources(sequence)) {
      const { shots, frames, cues } = trackMarks(track)
      const refs = [track.director, ...shots, ...frames].flatMap(item => item?.entities ?? [])
      for (const cue of cues) if (cue.entity) refs.push(cue.entity)
      if (refs.some(ref => ref.entityId === entityId && (!remainingVariants ||
        (ref.variantId !== undefined && !remainingVariants.has(ref.variantId))))) {
        throw new Error(`「${sequence.name}」的「${track.name}」仍在引用该实体或变体`)
      }
    }
  }
}

function save<T extends { id: string }>(items: T[], item: T): void {
  const index = items.findIndex(other => other.id === item.id)
  if (index < 0) items.push(item)
  else items[index] = item
}

export function applyEntityEdit(project: CreationProject, op: string, args: Record<string, unknown>, indexedAssets?: Map<string, Asset>): void {
  if (op === 'entities.link' || op === 'entities.display') {
    const entity = project.entities.find(e => e.id === args.id)
    if (!entity) throw new Error('找不到实体')
    if (op === 'entities.display') {
      const variant = entity.variants.find(v => v.id === args.variantId)
      if (variant) entity.displayVariantId = variant.id
      else if (!args.variantId) delete entity.displayVariantId
      else throw new Error('找不到实体变体')
      return
    }
    const folder = String(args.folderId)
    const links = new Set(entity.links)
    if (args.enabled) {
      if (!assetFolders(project).has(folder)) throw new Error('请选择当前工程的目录')
      links.add(folder)
    } else links.delete(folder)
    if (links.size) entity.links = [...links]
    else delete entity.links
    entity.updatedAt = Date.now()
    return
  }
  if (op === 'entities.remove') {
    const index = project.entities.findIndex(entity => entity.id === args.id)
    if (index < 0) throw new Error('找不到要删除的实体')
    checkTimelineRefs(project, project.entities[index].id)
    project.entities.splice(index, 1)
    return
  }
  const assets = indexedAssets ?? assetsById(project)
  if (op === 'types.save') {
    const type = template(args.type as EntityType)
    if (type.id === localType.id) throw new Error('请在实体内编辑自定义属性')
    for (const entity of project.entities) {
      if (entity.typeId !== type.id) continue
      const combined = template(withCustomFields(type, entity))
      readLook(entity, combined, assets)
      for (const variant of entity.variants) readLook(variant, combined, assets)
    }
    save(project.types, type)
    return
  }
  if (op !== 'entities.save') throw new Error(`未知实体操作：${op}`)
  const source = args.entity as CreationEntity
  const previous = project.entities.find(item => item.id === source.id)
  const typeId = previous?.typeId === localType.id ? localType.id : source.typeId ?? previous?.typeId ?? localType.id
  const shared = typeId === localType.id ? localType : entityType(project, typeId)
  const customFields = source.customFields ?? previous?.customFields ?? []
  const type = customFields.length ? template({ ...shared, fields: [...shared.fields, ...customFields] }) : shared
  const ids = new Set<string>()
  const variants = (source.variants ?? []).map(variant => {
    const key = { id: variant.id ? required(variant.id, 'ID') : randomUUID(), name: variant.name?.trim() ?? '' }
    if (ids.has(key.id)) throw new Error(`变体 ID 重复：${key.id}`)
    ids.add(key.id)
    const old = previous?.variants.find(v => v.id === key.id)
    const unnamedDirectory = !key.name && (old?.name || old?.unnamedDirectory || variant.unnamedDirectory)
    return { ...key, ...readLook(variant, type, assets, true), ...(unnamedDirectory && { unnamedDirectory }) }
  })
  const entity: CreationEntity = {
    ...identity(source), typeId: type.id, description: '', values: {}, assetIds: [],
    ...readLook(source, type, assets, true), variants, updatedAt: Date.now()
  }
  let mode = source.variantMode ?? previous?.variantMode
  if (mode === 'only' && !variants.length && source.baseName?.trim()) mode = 'independent'
  if (mode) entity.variantMode = mode
  const display = source.displayVariantId ?? previous?.displayVariantId
  if (display && ids.has(display)) entity.displayVariantId = display
  const folder = source.folderId ?? previous?.folderId
  if (folder) setEntityFolder(project, entity, folder)
  const relations = source.relations ?? previous?.relations
  if (relations?.length) {
    const targets = new Set(project.entities.map(e => e.id))
    entity.relations = relations.map(ref => {
      if (ref.entityId === entity.id || !targets.has(ref.entityId)) throw new Error('请选择工程中的其他实体')
      const note = ref.note?.trim()
      return { entityId: ref.entityId, label: required(ref.label, '关系名称'), ...(note && { note }) }
    })
  }
  const tags = source.tags ?? previous?.tags
  if (tags) entity.tags = [...new Set(tags.map(tag => required(tag, '标签名称')))]
  if (customFields.length) entity.customFields = type.fields.slice(shared.fields.length)
  const baseName = mode === 'only' ? undefined : source.baseName === undefined ? previous?.baseName : source.baseName.trim()
  if (mode === 'independent' || baseName === '') {
    entity.baseName = baseName ?? ''
    if (!entity.baseName) entity.unnamedDirectory = previous?.baseName || previous?.unnamedDirectory || source.unnamedDirectory || (previous && previous.variantMode !== 'only' ? '基础设定' : '未命名变体')
  } else if (baseName && baseName !== '基础设定') entity.baseName = baseName
  const links = new Set(source.links ?? previous?.links)
  if (links.size) {
    const folders = assetFolders(project)
    for (const id of links) if (!folders.has(id)) throw new Error('请选择当前工程的目录')
    entity.links = [...links]
  }
  if (previous?.variants.some(variant => !ids.has(variant.id))) checkTimelineRefs(project, entity.id, ids)
  if (project.entityTags || shared === localType) {
    if (!folder && shared !== localType) {
      const found = project.folderLocations?.find(f => f.parent === 'entity:' && f.name === shared.name)
      if (found) entity.folderId = found.id
      else {
        const key = randomUUID()
        entity.folderId = 'folder:' + key
        ;(project.libraryFolders ??= []).push(key)
        ;(project.folderLocations ??= []).push({ id: entity.folderId, name: shared.name, parent: 'entity:' })
      }
    }
    localizeEntity(project, entity, shared)
  }
  save(project.entities, entity)
}

export function effectiveLook(entity: CreationEntity, variant?: CreationEntity['variants'][number]): Partial<EntityLook> {
  if (!variant) return entity
  if (entity.variantMode) return variant
  const { description, voice, coverId, assetIds, values } = entity
  const merged: Partial<EntityLook> = { description, voice, coverId, assetIds, ...variant, values: { ...values, ...variant.values } }
  for (const name of variant.excludedFields ?? []) delete merged.values?.[name]
  // A variant may replace the entire media selection, including the inherited main image.
  if (variant.assetIds && !variant.coverId && merged.coverId && !variant.assetIds.includes(merged.coverId)) {
    delete merged.coverId
  }
  return merged
}

export function defaultVariant(entity: CreationEntity) {
  if (entity.variantMode === 'only') return entity.variants.find(v => v.id === entity.displayVariantId) ?? entity.variants[0]
}

function resolveLook(project: CreationProject, ref: EntityRef, assets: Map<string, Asset>) {
  const entity = project.entities.find(entity => entity.id === ref.entityId)
  if (!entity) throw new Error(`找不到实体：${ref.entityId}`)
  const variant = ref.variantId === undefined ? defaultVariant(entity) : entity.variants.find(v => v.id === ref.variantId)
  if (ref.variantId !== undefined && !variant) throw new Error(`「${entity.name}」没有该变体：${ref.variantId}`)
  const type = withCustomFields(entityType(project, entity.typeId), entity)
  const merged = effectiveLook(entity, variant)
  const suffix = variant ? variant.name : entity.variantMode === 'only' ? '' : entity.baseName
  const look: EntityLook & { name: string } = {
    name: suffix ? `${entity.name}·${suffix}` : entity.name,
    description: '', values: {}, assetIds: [], ...readLook(merged, type, assets)
  }
  return { name: entity.name, type, look }
}

export function resolveEntity(project: CreationProject, ref: EntityRef): EntityLook & { name: string } {
  return resolveLook(project, ref, assetsById(project)).look
}

// The title is for the editor. Resolve the ID even after a rename.
export function assetMentions(project: CreationProject, text: string, render: (item: Asset, title: string) => string, missing?: 'keep' | 'remove'): string {
  return text.replace(/@【([^【】\n]*)#([^#【】\s]+)】/gu, (_, title: string, key: string) => {
    const items = project.assets.filter(a => a.id.startsWith(key))
    if (!items.length && missing) return missing === 'keep' ? _ : ''
    if (items.length !== 1) throw new Error(`请重新选择素材「${title}」`)
    return render(items[0], title)
  })
}

// Picker tokens carry project-local identity. Their displayed title may predate a rename.
export function entityTokens(project: CreationProject, text: string, render: (ref: EntityRef, title: string) => string) {
  return text.replace(/@〔([^〔〕\n]*)#([^#〔〕/\s]+)(?:\/([^#〔〕/\s]+))?〕/gu,
    (_, title: string, key: string, variant?: string) => {
      const pick = <T extends { id: string }>(items: T[], prefix: string) => {
        const matches = items.filter(item => item.id.startsWith(prefix))
        if (matches.length !== 1) throw new Error(`请重新选择实体「${title}」`)
        return matches[0]
      }
      const entity = pick(project.entities, key)
      return render({ entityId: entity.id, ...(variant && { variantId: pick(entity.variants, variant).id }) }, title)
    })
}

// Match the longest known label so a Chinese verb can immediately follow a mention.
export function mentions(project: CreationProject,
  input: Pick<GenerationInput, 'prompt' | 'entities' | 'mode' | 'trackId'> & { parents?: (EntityRef[] | undefined)[]; materialTags?: boolean },
  add: (ref: EntityRef, inherited: boolean) => void, tag?: (ref: EntityRef) => string): string {
  if (!input.prompt.includes('@')) return input.prompt
  const labels: { name: string; ref: EntityRef; explicit?: boolean }[] = project.entities.flatMap(entity => [
    { name: entity.name, ref: { entityId: entity.id } },
    ...(entity.variantMode === 'only' || entity.baseName === '' ? [] : [{ name: `${entity.name}·${entity.baseName ?? '变体 1'}`, ref: { entityId: entity.id }, explicit: true }]),
    ...entity.variants.filter(variant => variant.name).map(variant => ({ name: `${entity.name}·${variant.name}`,
      ref: { entityId: entity.id, variantId: variant.id } }))
  ])
  let prompt = '', cursor = 0
  for (const match of input.prompt.matchAll(/(?<![\w@])@(?=[^\s@])/g)) {
    if (match.index < cursor) continue
    const start = match.index + 1
    if (input.prompt[start] === '〔') {
      const end = input.prompt.indexOf('〕', start)
      const token = input.prompt.slice(match.index, end + 1)
      const resolved = entityTokens(project, token, ref => {
        add(ref, false)
        return tag ? tag(ref) : input.mode === 'tts' ? '' : resolveEntity(project, ref).name
      })
      if (!token || resolved === token) throw new Error('请重新选择实体')
      prompt += input.prompt.slice(cursor, match.index) + resolved
      cursor = end + 1
      continue
    }
    // Provider material tags are numbered within each media type, independently of cast names.
    if (input.materialTags && /^(?:image|video|audio)_?[1-9]\d*\b/.test(input.prompt.slice(start))) continue
    const matches = labels.filter(({ name }) => input.prompt.startsWith(name, start) &&
      !(/\w$/.test(name) && /\w/.test(input.prompt.charAt(start + name.length))))
    const length = matches.reduce((max, { name }) => Math.max(max, name.length), 0)
    if (!length || input.prompt[start + length] === '·') {
      throw new Error(`找不到实体或变体：${input.prompt.slice(start).split(/[\s，。！？,!?@]/u, 1)[0]}`)
    }
    const exact = matches.filter(({ name }) => name.length === length)
    const scope = [input.entities, ...input.parents ?? []].find(group =>
      group?.some(id => exact.some(({ ref }) => id.entityId === ref.entityId)))
    const pinned = exact.filter(({ ref }) => scope?.some(id => id.entityId === ref.entityId && id.variantId === ref.variantId))
    prompt += input.prompt.slice(cursor, match.index)
    cursor = start + length
    // Compiled directions have already contributed their IDs. Two shots may use the same label for different looks.
    if (input.trackId && pinned.length && input.mode !== 'tts') {
      prompt += tag ? tag(pinned[0].ref) : exact[0].name
      continue
    }
    const byEntity = exact.filter(({ ref }) => scope?.some(id => id.entityId === ref.entityId))
    const choices = pinned.length ? pinned : byEntity.length ? byEntity : exact
    if (choices.length > 1) throw new Error(`「${choices[0].name}」重名，请用实体和变体 ID 指定`)
    const { name, ref, explicit } = choices[0]
    // A single selected look also binds the bare name, without adding the base images a second time.
    const selected = scope?.filter(id => id.entityId === ref.entityId)
    let look = ref
    if (!explicit && ref.variantId === undefined) {
      if (selected?.length === 1) look = selected[0]
      else if (!selected?.length) {
        const entity = project.entities.find(e => e.id === ref.entityId)!
        const unnamed = entity.variants.filter(v => !v.name)
        if (unnamed.length + Number(entity.baseName === '') > 1) throw new Error(`「${name}」有多个未命名变体，请指定变体 ID`)
        if (unnamed.length) look = { entityId: entity.id, variantId: unnamed[0].id }
      }
    }
    add(look, !explicit && ref.variantId === undefined && scope !== undefined && scope !== input.entities)
    prompt += tag ? tag(look) : input.mode === 'tts' ? '' : name
  }
  return prompt + input.prompt.slice(cursor)
}

export function resolveGenerationInput(project: CreationProject, input: GenerationInput): GenerationInput {
  const assets = assetsById(project)
  const refs = new Map<string, EntityRef>()
  const add = (ref: EntityRef) => refs.set(JSON.stringify([ref.entityId, ref.variantId]), { ...ref })
  input.entities?.forEach(add)
  const descriptions: string[] = []
  const chosen = new Set(input.assetIds.map(id => {
    const item = asset(assets, id, input.kind === 'image' ? 'image' : undefined)
    if (item.kind === 'text') throw new Error('文本不可用作生成素材')
    return item.id
  }))
  const materialTags = (input.provider === 'evolink' || input.provider === 'evolink-cli') && input.kind === 'video'
  const material = (item: Asset) => {
    asset(assets, item.id, input.kind === 'image' ? 'image' : undefined)
    if (item.kind === 'text') throw new Error('文本不可用作生成素材')
    chosen.add(item.id)
    if (input.mode === 'tts') return ''
    const index = [...chosen].filter(id => assets.get(id)?.kind === item.kind).indexOf(item.id) + 1
      + Number(input.mode === 'animatic' && item.kind === 'video')
    return materialTags ? `@${item.kind}${index}` : `${item.kind === 'image' ? '参考图' : item.kind === 'audio' ? '参考音频' : '参考视频'} ${index}`
  }
  const prompt = mentions(project, { ...input, prompt: assetMentions(project, input.prompt, material), materialTags }, add,
    ref => input.mode === 'tts' ? '' : project.entities.find(entity => entity.id === ref.entityId)!.name)
  // Exclude preview-only frames before numbering automatic references.
  const local = new Set<string>()
  if (input.trackId && input.kind === 'video') {
    const sequence = project.sequences.find(s => s.id === input.sequenceId)
    const track = sequence && subject(sequence, input.trackId)
    if (track) for (const frame of track.frames ?? []) {
      if (!frame.submit && frame.at >= 0 && frame.at < track.duration && !chosen.has(frame.assetId)) local.add(frame.assetId)
    }
  }
  const voices = new Set<string>()
  for (const ref of refs.values()) {
    const { name, type, look } = resolveLook(project, ref, assets)
    if (input.mode === 'tts') {
      if (look.voice) voices.add(look.voice)
      continue
    }
    const accepts = (item: Asset) => !local.has(item.id) && (item.kind === 'image'
      ? input.kind === 'image' || input.kind === 'video'
      : item.kind === 'audio' && input.kind === 'video')
    const media = new Set(look.coverId ? [look.coverId, ...look.assetIds] : look.assetIds)
    // The editor groups these legacy slots with ordinary image and audio references.
    for (const field of type.fields) {
      if ((field.name === '三视图' && field.kind === 'image') || (field.name === '声音样本' && field.kind === 'audio')) {
        const id = look.values[field.name]
        if (typeof id === 'string' && id) media.add(id)
      }
    }
    const bindings = [...media].map(id => asset(assets, id)).filter(accepts).map(item =>
      `${item.kind === 'audio' ? '音色参考' : '外观参考'}：${material(item)}`)
    const lines = [name]
    const description = assetMentions(project, look.description, item => accepts(item) ? material(item) : '').trim()
    if (description) lines.push(`描述：${description}`)
    if (bindings.length) lines.push(bindings.join('；'))
    descriptions.push(lines.join('\n'))
  }
  const voice = input.voice || (voices.size === 1 ? [...voices][0] : undefined)
  const details = descriptions.join('\n\n')
  const text = input.mode === 'tts' ? prompt.trim() : prompt
  return {
    ...input, prompt: details && !text.startsWith(details) ? [details, text].filter(Boolean).join('\n\n') : text,
    assetIds: [...chosen], ...(refs.size || input.entities ? { entities: [...refs.values()] } : {}),
    ...(voice ? { voice } : {})
  }
}
