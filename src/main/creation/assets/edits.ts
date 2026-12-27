import { randomUUID } from 'node:crypto'
import { stat } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import type { Asset, CreationEntity, CreationProject, OpenProject } from '../../../shared/creation'
import { assetDestination, assetDirectories, assetLayout, entityFolder, checkEntityFolder, createAssetFolder, folderBranch, diskKey, linkAsset, placeAsset, primary } from '../folders'
import { sources } from '../lanes'
import { strings, byId, type ItemProgress, original } from './common'
import { withCopies, independentCopy, type AssetRename, renameOriginal } from './files'
import { stageMedia, importAssets } from './imports'
import { inlineMedia, entityMedia, sequenceMedia } from './references'

async function relink(open: OpenProject, index: number, file: string) {
  const { assets, jobs, sequences, entities, types } = open.project
  const previous = assets[index]
  const { id, path } = previous
  const online = await stat(join(dirname(open.entry.file), path)).then(info => info.isFile(), error => {
    if (error.code !== 'ENOENT') throw error
    return false
  })
  const [replacement] = await stageMedia(open, [file], { previous })
  const producer = jobs.find(job => job.status === 'done' && (job.outputId === id || job.outputIds?.includes(id) || (!job.outputId && job.id === previous.jobId)))
  if (!online) {
    // An explicit repair restores this original, not other snapshots sharing its logical ID.
    if (producer && !producer.outputId) producer.outputId = id
    if (producer || previous.jobId) replacement.jobId = producer?.id ?? previous.jobId
    assets[index] = replacement
    const restored = (ref: Asset) => ref.id === id && ref.path === path
    for (const job of jobs) {
      if (job.references?.some(restored)) {
        job.references = job.references.map(ref => restored(ref) ? { ...ref, name: replacement.name, path: replacement.path } : ref)
      }
    }
    return
  }
  const take = previous.jobId || producer || open.project.nodes?.some(node => node.audioOutputs?.some(t => t.assetId === id))
    || sequences.some(seq => sources(seq).some(t => t.selectedId === id || t.versions?.includes(id)))
  if (take) {
    // Keep the original ID with the receipt, prepared inputs, versions and their paired sound.
    // The replacement is an independent library item used by the editable references only.
    replacement.id = randomUUID()
    delete replacement.links
    assets.push(replacement)
    const replace = (key: string) => key === id ? replacement.id : key
    const definitions = byId(types).index
    for (const entity of entities) entityMedia(open.project, entity, definitions.get(entity.typeId), replace)
    for (const sequence of sequences) sequenceMedia(open.project, sequence, replace, true)
    for (const node of open.project.nodes ?? []) node.prompt = inlineMedia(open.project, replace)(node.prompt)
    return
  }
  // Older jobs only recorded IDs. Pin their last known originals before the first relink.
  const legacy = jobs.filter(job => !job.references?.length && job.input.assetIds.includes(id))
  if (legacy.length) {
    const library = byId(assets).index
    for (const job of legacy) {
      const refs = job.input.assetIds.map(key => library.get(key))
      if (refs.every(asset => asset !== undefined)) job.references = refs.map(original)
    }
  }
  ;(open.project.retiredEntityPaths ??= []).push(previous.path)
  assets[index] = replacement
}

async function copyFolder({ project, entry }: OpenProject, source: string, parent: string) {
  const { layout, branch, item } = folderBranch(project, source)
  if (branch.has(parent)) throw new Error('请选择文件夹以外的目标目录')
  const names = new Set([...layout.directories.values()].map(diskKey))
  let title = item.name
  for (let n = 2; names.has(diskKey(layout.directories.get(parent) + '/' + title)); n++) title = item.name + ' (' + n + ')'
  const folders = new Map<string, string>()
  const copies: CreationEntity[] = []
  const media = new Map<string, string>()
  for (const node of layout.tree) {
    if (node.shortcut || !branch.has(node.id)) continue
    const target = node.id === source ? parent : folders.get(node.parent)!
    if (node.id.startsWith('group:entity:')) {
      checkEntityFolder(project, parent)
      const entity = structuredClone(project.entities.find(e => 'group:entity:' + e.id === node.id)!)
      const prior = entity.id
      entity.id = randomUUID()
      entity.folderId = target
      for (const look of ['', ...entity.variants.map(v => v.id)]) {
        folders.set(entityFolder(prior, look), entityFolder(entity.id, look))
      }
      copies.push(entity)
      project.entities.push(entity)
    } else if (!folders.has(node.id)) {
      folders.set(node.id, createAssetFolder(project, node.id === source ? title : node.name, target))
    }
  }
  for (const link of [...(project.folderLinks ?? [])]) {
    const target = folders.get(link.parent)
    if (target) project.folderLinks!.push({ parent: target, id: folders.get(link.id) ?? link.id })
  }
  const root = dirname(entry.file)
  const directories = assetDirectories(project)
  await withCopies(root, async copy => {
    for (const original of [...project.assets]) {
      const folder = folders.get(primary(original))
      let asset = original
      if (folder) {
        const path = await copy(join(root, original.path), directories.get(folder))
        asset = independentCopy(original, randomUUID(), path, assetDestination(project, folder))
        media.set(original.id, asset.id)
        project.assets.push(asset)
      }
      for (const id of original.links ?? []) {
        const target = folders.get(id)
        if (target) linkAsset(asset, target)
      }
    }
    for (const entity of copies) {
      entityMedia(project, entity, project.types.find(t => t.id === entity.typeId), id => media.get(id) ?? id, 'keep')
    }
  })
}

export function updateTags(project: CreationProject, args: Record<string, unknown>, entities: boolean) {
  const items: { id: string; tags?: string[]; updatedAt: number }[] = entities ? project.entities : project.assets
  const catalog = entities ? 'entityTags' : 'libraryTags'
  const palette = entities ? 'entityTagColors' : 'tagColors'
  const tag = String(args.tag ?? '').trim()
  const action = args.tagAction
  const global = action === 'rename' || action === 'delete'
  if (!global && action !== 'add' && action !== 'remove') throw new Error('请选择标签操作')
  const next = action === 'rename' && typeof args.newTag === 'string' ? args.newTag.trim() : ''
  if (!tag || action === 'rename' && !next) throw new Error('请填写标签名称')
  const library = new Set([...(project[catalog] ?? []), ...items.flatMap(asset => asset.tags ?? [])])
  if (global) library.delete(tag)
  if (next) library.add(next)
  if (action === 'add') library.add(tag)
  const colors = new Map(Object.entries(project[palette] ?? {}))
  const old = colors.get(tag)
  if (global) colors.delete(tag)
  const destination = next || tag
  if (action === 'add' || next) {
    const color = args.tagColor ?? colors.get(destination) ?? old
    if (typeof color === 'string' && /^#[0-9a-f]{6}$/i.test(color)) colors.set(destination, color.toUpperCase())
  }
  const targets = global ? items : strings(args.ids).map(byId(items).get)
  const updatedAt = Date.now()
  for (const asset of targets) {
    const tags = asset.tags ?? []
    if (action === 'add') {
      if (tags.includes(tag)) continue
      asset.tags = [...tags, tag]
    } else {
      if (!tags.includes(tag)) continue
      asset.tags = [...new Set(tags.map(value => value === tag ? next : value).filter(Boolean))]
    }
    asset.updatedAt = updatedAt
  }
  project[catalog] = [...library]
  if (colors.size) project[palette] = Object.fromEntries(colors)
  else delete project[palette]
}

export async function applyAssetEdit(open: OpenProject, op: string, args: Record<string, unknown>, progress?: ItemProgress,
  pending?: AssetRename[]): Promise<void> {
  const { assets } = open.project
  switch (op) {
    case 'assets.import':
      await importAssets(open, strings(args.paths), typeof args.folderId === 'string' ? args.folderId : undefined,
        progress, typeof args.entityKind === 'string' ? args.entityKind : undefined)
      return
    case 'assets.copy': {
      if (typeof args.sourceFolder === 'string') return copyFolder(open, args.sourceFolder, String(args.folderId))
      const selected = strings(args.ids).map(byId(assets).get)
      const root = dirname(open.entry.file)
      const added = await importAssets(open, selected.map(a => join(root, a.path)), args.folderId as string, progress)
      added.forEach((asset, i) => { asset.tags = [...selected[i].tags] })
      return
    }
    case 'assets.move':
    case 'assets.update': {
      if (typeof args.tag === 'string') {
        updateTags(open.project, args, false)
        return
      }
      const selected = strings(args.ids).map(byId(assets).get)
      const folder = args.folderId !== undefined || typeof args.folder === 'string'
        ? assetDestination(open.project, args.folderId, args.folder) : undefined
      const link = args.link ?? args.unlink
      if (link !== undefined) assetDestination(open.project, link)
      if ([folder?.id, args.link].some(key => key === 'image' || key === 'output:image') && selected.some(a => a.kind !== 'image')) {
        throw new Error('图像目录只接收图片')
      }
      const directories = assetDirectories(open.project)
      const inText = (key: unknown) => {
        if (typeof key !== 'string') return false
        const path = directories.get(key)
        return key === 'text' || path === 'assets/文本' || path?.startsWith('assets/文本/') === true
      }
      if ([folder?.id, args.link].some(inText) && selected.some(a => a.kind !== 'text')) {
        throw new Error('文本目录只接收文本文件')
      }
      const tags = args.tags === undefined ? undefined : [...new Set(strings(args.tags).map(tag => tag.trim()).filter(Boolean))]
      if (typeof args.name === 'string') {
        if (selected.length !== 1) throw new Error('请一次重命名一个文件')
        await renameOriginal(open, selected[0], args.name.trim(), pending)
      }
      const updatedAt = Date.now()
      const tree = (args.from as { tree?: string } | undefined)?.tree
      const branch = tree && tree !== 'folder:' ? new Set([tree]) : undefined
      if (branch) for (const node of assetLayout(open.project).tree) {
        if (!node.shortcut && branch.has(node.parent)) branch.add(node.id)
      }
      for (const asset of selected) {
        // A flat selection can contain originals and links from different subdirectories.
        let from = args.from
        if (branch && !branch.has(primary(asset))) {
          from = asset.links?.find(id => branch.has(id))
          if (!from) continue
        }
        if (op === 'assets.move' && folder && typeof from === 'string' && asset.links?.includes(from)) {
          // Moving a linked entry leaves the original in its own directory.
          linkAsset(asset, from, true)
          linkAsset(asset, folder.id)
        } else if (folder) placeAsset(asset, folder)
        if (typeof link === 'string') linkAsset(asset, link, args.unlink !== undefined)
        if (tags) asset.tags = [...tags]
        if (folder || tags || args.name !== undefined) asset.updatedAt = updatedAt
      }
      return
    }
    case 'assets.relink': {
      const index = assets.findIndex(item => item.id === args.id)
      if (index < 0 || typeof args.path !== 'string') throw new Error('请选择素材和重连文件')
      return relink(open, index, args.path)
    }
    default: throw new Error(`未知素材操作：${op}`)
  }
}
