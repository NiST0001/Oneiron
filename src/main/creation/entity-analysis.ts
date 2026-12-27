import { randomUUID } from 'node:crypto'
import { parse } from 'node:path'
import type { CreationEntity, EntityRef, OpenProject } from '../../shared/creation'
import type { AssetRename } from './assets'
import { byId, strings } from './assets/common'
import { applyEntityEdit, resolveEntity } from './entities'
import { mergeEntities } from './entity-analysis/merge'
import { inspectEntities } from './entity-tools'
import { visitDependencies, type Relation } from './project-reports/dependencies'
import { readTextAsset, type TextWrite } from './texts'

type Args = Record<string, unknown>

function compare({ project }: OpenProject, args: Args) {
  const refs: EntityRef[] = Array.isArray(args.refs) ? args.refs : args.variantIds !== undefined
    ? strings(args.variantIds).map(variantId => ({ entityId: String(args.entityId), variantId }))
    : strings(args.ids).map(entityId => ({ entityId }))
  if (refs.length < 2) throw new Error('请选择至少两个实体或变体')
  const entities = byId(project.entities)
  const looks = refs.map(ref => {
    const entity = entities.get(ref.entityId)
    return { ...ref, tags: entity.tags ?? [], ...resolveEntity(project, ref) }
  })
  const different = (values: unknown[]) => new Set(values.map(value => JSON.stringify(value))).size > 1
  const differences = (['description', 'voice', 'coverId', 'assetIds', 'tags'] as const)
    .filter(key => different(looks.map(look => look[key])))
  const fields = [...new Set(looks.flatMap(look => Object.keys(look.values)))]
    .filter(key => different(looks.map(look => look.values[key])))
  return { looks, differences, fields }
}

async function consistency(open: OpenProject, args: Args) {
  const inspection = await inspectEntities(open, args)
  const entities = byId(open.project.entities).index
  const selected = args.ids === undefined ? undefined : new Set(strings(args.ids))
  const broken: Relation[] = [], snapshots: Relation[] = []
  await visitDependencies(open, edge => {
    if (!edge.entityId && edge.role !== 'entityMention') return
    if (selected && (!edge.entityId || !selected.has(edge.entityId))) return
    const entity = entities.get(edge.entityId!)
    if (!entity || edge.variantId && !entity.variants.some(v => v.id === edge.variantId)) {
      ;(edge.from.jobId ? snapshots : broken).push(edge)
    }
  })
  const duplicateVariants: { entityId: string; name: string }[] = []
  for (const entity of entities.values()) {
    if (selected && !selected.has(entity.id)) continue
    const names = new Set<string>()
    if (entity.variantMode !== 'only') names.add((entity.baseName ?? '变体 1').toLowerCase())
    for (const variant of entity.variants) {
      const name = variant.name.trim().toLowerCase()
      if (names.has(name)) duplicateVariants.push({ entityId: entity.id, name: variant.name })
      names.add(name)
    }
  }
  return { ...inspection, duplicateVariants, broken, snapshots }
}

// Local extraction: explicit cast / setting lines and media file stems, without inference.
async function extract(open: OpenProject, args: Args) {
  const { project } = open
  const assets = byId(project.assets)
  const candidates = new Map<string, { descriptions: Set<string>; tags: Set<string>; assetIds: string[] }>()
  const tags = strings(args.tags ?? [])
  function candidate(name: string) {
    const item = candidates.get(name) ?? { descriptions: new Set<string>(), tags: new Set(tags), assetIds: [] as string[] }
    candidates.set(name, item)
    return item
  }
  function scan(text: string) {
    for (const line of text.split(/\r?\n/)) {
      const match = line.match(/^\s*(?:#{1,6}\s+|[-*+]\s+)?(?:(角色|人物|场景|道具|风格|实体)\s*[:：]\s*|【(角色|人物|场景|道具|风格|实体)】\s*)([^:：]+?)(?:\s*[:：]\s*(.*))?\s*$/u)
      if (!match) continue
      for (const name of match[3].split(/[，,、]/u).map(s => s.trim()).filter(Boolean)) {
        const item = candidate(name)
        item.tags.add(match[1] ?? match[2])
        if (match[4]?.trim()) item.descriptions.add(match[4].trim())
      }
    }
  }
  if (typeof args.text === 'string') scan(args.text)
  const ids = [...strings(args.assetIds ?? [])]
  if (typeof args.assetId === 'string') ids.push(args.assetId)
  for (const id of new Set(ids)) {
    const asset = assets.get(id)
    if (asset.kind === 'text') scan((await readTextAsset(open, id)).content)
    else candidate(parse(asset.name).name).assetIds.push(id)
  }
  if (!candidates.size) throw new Error('请提供媒体素材或「角色：名称：描述」等设定行')
  const existing = new Set(project.entities.map(entity => entity.name))
  const created: EntityRef[] = [], skipped: string[] = []
  for (const [name, item] of candidates) {
    if (existing.has(name)) { skipped.push(name); continue }
    const entityId = randomUUID(), variantId = randomUUID()
    const entity: Partial<CreationEntity> = {
      id: entityId, name, tags: [...item.tags], typeId: args.typeId as string | undefined,
      folderId: args.folderId as string | undefined, variantMode: 'only', variants: [{
        id: variantId, name: String(args.variantName ?? '变体 1'), description: [...item.descriptions].join('\n'),
        assetIds: item.assetIds, coverId: item.assetIds.find(id => assets.get(id).kind === 'image')
      }]
    }
    applyEntityEdit(project, 'entities.save', { entity }, assets.index)
    created.push({ entityId, variantId })
  }
  return { created, skipped }
}

export async function entityAnalysis(open: OpenProject, op: string, args: Args, _moves?: AssetRename[], texts?: TextWrite[]) {
  const { id: projectId, revision } = open.project
  switch (op) {
    case 'entities.compare': return { projectId, revision, ...compare(open, args) }
    case 'entities.consistency': return consistency(open, args)
    case 'entities.extract': return { projectId, revision, ...await extract(open, args) }
    case 'entities.merge': return { projectId, revision, ...await mergeEntities(open, args, texts) }
    default: throw new Error(`未知实体操作：${op}`)
  }
}
