import { randomUUID } from 'node:crypto'
import { basename, dirname, join } from 'node:path'
import { isDeepStrictEqual } from 'node:util'
import type { Asset, CreationProject, Director, EntityRef, GenerationJob, OpenProject, Track } from '../../../shared/creation'
import { entityTokens, localType, mentions } from '../entities'
import { assetDirectories, clipOutput, entityFolder, transferFolders, videoFolder } from '../folders'
import { sources, subject } from '../lanes'
import { trackMarks } from '../timeline'
import { strings, byId, type ItemProgress, reportItem, original } from './common'
import { withCopies } from './files'
import { inlineMedia, entityMedia, sequenceMedia } from './references'

// Copies carry finished recipes only. Moving the original directory keeps its jobs and service identities intact.
export function copyContents(project: CreationProject, renewJobIds = true): CreationProject {
  const entities = byId(project.entities).index
  const sequences = byId(project.sequences).index
  const assets = new Map(project.assets.map(asset => [asset.id, { ...asset }]))
  const outputs = new Map<string, string>()
  for (const asset of project.assets) if (asset.jobId) outputs.set(asset.jobId, asset.id)
  const receipts = new Map<string, GenerationJob>()
  const jobs = project.jobs.filter(job => job.status === 'done').map((job): GenerationJob => {
    const { id, createdAt, status, outputId = outputs.get(id), references } = job
    // Expanded text and originals outlive their editable entities, variants and tracks.
    const input = { ...job.input }
    if (input.entities) input.entities = input.entities.filter(ref => {
      const entity = entities.get(ref.entityId)
      return entity && (!ref.variantId || entity.variants.some(variant => variant.id === ref.variantId))
    })
    const sequence = input.sequenceId && sequences.get(input.sequenceId)
    if (!sequence) delete input.sequenceId
    if (!sequence || !subject(sequence, input.trackId)) delete input.trackId
    // Providers consume originals in input order, by ID, even if the snapshot rows were reordered.
    const copy: GenerationJob = { id: renewJobIds ? randomUUID() : id, createdAt, status, outputId, input }
    if (job.nodeId) copy.nodeId = job.nodeId
    if (job.canvasId) copy.canvasId = job.canvasId
    if (job.outputIds) copy.outputIds = [...job.outputIds]
    if (job.draft) copy.draft = structuredClone(job.draft)
    if (references?.length) copy.references = input.assetIds.map(byId(references).get).map(original)
    receipts.set(id, copy)
    return copy
  })
  // Undo may retire a library row. Prefer the snapshot carrying the receipt over a later relink of the same ID.
  for (const job of jobs) for (const ref of job.references ?? []) {
    const receipt = ref.jobId && receipts.get(ref.jobId)
    const current = assets.get(ref.id)
    if (!receipt || (current && current.path !== ref.path)) continue
    receipt.outputId ??= ref.id
    if (!current) assets.set(ref.id, { ...ref })
  }
  const producers = new Map(jobs.flatMap(job => (job.outputIds ?? [job.outputId]).map(id => [id, job.id] as const)))
  function producer(asset: Asset) {
    const current = assets.get(asset.id)
    const id = current && current.path !== asset.path ? asset.jobId && receipts.get(asset.jobId)?.id : producers.get(asset.id)
    if (id) asset.jobId = id
    else delete asset.jobId
  }
  for (const asset of assets.values()) producer(asset)
  for (const job of jobs) for (const ref of job.references ?? []) {
    producer(ref)
    if (!assets.has(ref.id)) assets.set(ref.id, { ...ref })
  }
  return { ...project, assets: [...assets.values()], jobs }
}

export async function transferAssets(source: OpenProject, target: OpenProject, args: Record<string, unknown>, progress?: ItemProgress): Promise<void> {
  // Reserve each ID before following its edges: output -> job -> sequence -> version -> output.
  const pending: (() => void)[] = []
  function collect<T extends { id: string }>(items: T[], visit?: (copy: T) => void) {
    const { index, get } = byId(items)
    const copies = new Map<string, T>()
    function take(id: string): T {
      const existing = copies.get(id)
      if (existing) return existing
      const copy = structuredClone(get(id))
      copy.id = randomUUID()
      copies.set(id, copy)
      if (visit) pending.push(() => visit(copy))
      return copy
    }
    return { index, get, copies, ref: (id: string): string => take(id).id }
  }

  // Track and variant IDs only have meaning within their own sequence or entity.
  const children = new Map<string, string>()
  function child(parent: string, id: string): string {
    const key = `${parent}:${id}`
    if (!children.has(key)) children.set(key, randomUUID())
    return children.get(key)!
  }

  // collect() allocates the new IDs after selecting the requested dependency graph.
  const project = copyContents(source.project, false)
  function producer(asset: Asset) {
    if (asset.jobId && jobs.index.has(asset.jobId)) asset.jobId = jobs.ref(asset.jobId)
    else delete asset.jobId
  }
  const assets = collect(project.assets, producer)
  const types = collect(project.types)
  const typeIds = new Map<string, string>()
  const entityFolders = new Map<string, string>()
  const entities = collect(project.entities, entity => {
    for (const ref of entity.relations ?? []) ref.entityId = entities.ref(ref.entityId)
    delete entity.links
    delete entity.folderId
    const type = types.get(entity.typeId)
    if (!typeIds.has(type.id)) {
      const same = target.project.types.find(item => item.name === type.name && isDeepStrictEqual(item.fields, type.fields))
      if (type.id === localType.id && !target.project.types.some(t => t.id === localType.id)) {
        target.project.types.push(localType)
      }
      typeIds.set(type.id, type.id === localType.id ? localType.id : same?.id ?? types.ref(type.id))
    }
    entity.typeId = typeIds.get(type.id)!
    entityMedia(project, entity, type, assets.ref)
    if (entity.displayVariantId) entity.displayVariantId = child(entity.id, entity.displayVariantId)
    for (const variant of entity.variants) variant.id = child(entity.id, variant.id)
  })
  function entityRef(ref: EntityRef): EntityRef {
    const entityId = entities.ref(ref.entityId)
    return { entityId, ...(ref.variantId && { variantId: child(entityId, ref.variantId) }) }
  }
  // Uncompiled directions can mention a look by name only. Keep the original text and use the same
  // resolver as generation to bind the copied IDs, including when the destination already has a namesake.
  const remapCast = (text: string) => entityTokens(project, text, (ref, title) => {
    const { entityId, variantId } = entityRef(ref)
    return `@〔${title}#${entityId.slice(0, 8)}${variantId ? '/' + variantId.slice(0, 8) : ''}〕`
  })
  function remapFields(fields?: Director['fields']) {
    if (fields) for (const key of Object.keys(fields)) fields[key] = remapCast(fields[key])
  }
  type Cast = Director['entities']
  function references(text: string, fields: Director['fields'], refs?: Cast, parents: Cast[] = [], materialTags = false) {
    const prompt = [text, ...Object.values(fields ?? {})].join('\n').replace(/@【[^【】\n]*】/gu, ' ')
    const local = [...refs ?? []]
    mentions(project, { prompt, entities: refs, parents, materialTags }, (ref, inherited) => {
      // Bare names follow later casting changes. Explicit variants stay pinned.
      if (!inherited && !local.some(r => r.entityId === ref.entityId && r.variantId === ref.variantId)) local.push(ref)
    })
    return local.length || refs ? local.map(entityRef) : undefined
  }
  function director(track: Track, item?: Director, ...parents: Cast[]) {
    if (!item) return
    const refs = references(item.prompt, item.fields, item.entities, parents, (track.provider === 'evolink' || track.provider === 'evolink-cli'))
    if (refs) item.entities = refs
    item.prompt = remapCast(item.prompt)
    remapFields(item.fields)
  }
  const sequences = collect(project.sequences, sequence => {
    sequenceMedia(project, sequence, assets.ref)
    for (const caption of sequence.captions ?? []) caption.id = randomUUID()
    for (const composition of sequence.compositions ?? []) {
      composition.id = randomUUID()
      for (const angle of composition.angles) {
        angle.id = child(composition.id, angle.id)
        angle.sequenceId = sequences.ref(angle.sequenceId)
      }
      for (const cut of composition.cuts) cut.angleId = child(composition.id, cut.angleId)
      if (composition.audioId) composition.audioId = child(composition.id, composition.audioId)
    }
    for (const template of sequence.directorTemplates ?? []) {
      references('', template.fields)
      remapFields(template.fields)
    }
    for (const track of sources(sequence)) {
      // Sending a cut to another project leaves the script and its excerpts in the source.
      delete track.scriptLink
      track.id = child(sequence.id, track.id)
      if (track.linkedTrackId) track.linkedTrackId = child(sequence.id, track.linkedTrackId)
      for (const clip of track.clips) {
        delete clip.scriptLink
        clip.id = randomUUID()
        // A soundtrack link may point at an AI track or a group shared by ordinary clips.
        if (clip.link) clip.link = child(sequence.id, clip.link)
      }
      const { shots, frames, cues } = trackMarks(track)
      // Resolve children before replacing the source IDs of their parents. The visible
      // opening can start inside the trimmed head; its actual cut owns that boundary.
      const cast = track.director?.entities
      let next = 0, shotCast: Cast
      for (const frame of frames) {
        while (next < shots.length) {
          const shot = shots[next]
          if ((shot.start === 0 ? track.headTrim?.opening ?? 0 : shot.start) > frame.at) break
          shotCast = shot.entities
          next++
        }
        frame.id = randomUUID()
        director(track, frame, shotCast, cast)
      }
      for (const shot of shots) {
        shot.id = randomUUID()
        director(track, shot, cast)
      }
      for (const cue of cues) {
        cue.id = randomUUID()
        const refs = references(cue.text, cue.fields, cue.entity ? [cue.entity] : undefined, [cast?.length === 1 ? cast : undefined])
        if (refs && (cue.entity || refs.length === 1)) cue.entity = refs[0]
        cue.text = remapCast(cue.text)
        remapFields(cue.fields)
      }
      director(track, track.director)
    }
  })
  const jobs = collect(project.jobs, job => {
    // An individual result transfer carries no canvas from the source project.
    delete job.nodeId
    delete job.canvasId
    const { input } = job
    if (job.outputId) job.outputId = assets.ref(job.outputId)
    if (job.outputIds) job.outputIds = job.outputIds.map(assets.ref)
    input.assetIds = input.assetIds.map(assets.ref)
    if (job.draft) {
      job.draft.assetIds = job.draft.assetIds.map(assets.ref)
      job.draft.prompt = remapCast(inlineMedia(project, assets.ref)(job.draft.prompt))
    }
    for (const ref of job.references ?? []) {
      ref.id = assets.ref(ref.id)
      producer(ref)
    }
    if (input.entities) input.entities = input.entities.map(entityRef)
    if (input.sequenceId) {
      input.sequenceId = sequences.ref(input.sequenceId)
      if (input.trackId) input.trackId = child(input.sequenceId, input.trackId)
    }
  })

  strings(args.assetIds ?? []).forEach(assets.ref)
  strings(args.entityIds ?? []).forEach(entities.ref)
  strings(args.sequenceIds ?? []).forEach(sequences.ref)
  for (const id of strings(args.jobIds ?? [])) if (jobs.index.get(id)?.outputId) jobs.ref(id)
  for (const visit of pending) visit()

  for (const [old, entity] of entities.copies) {
    entityFolders.set(entityFolder(old), entityFolder(entity.id))
    for (const variant of entities.get(old).variants) {
      entityFolders.set(entityFolder(old, variant.id), entityFolder(entity.id, child(entity.id, variant.id)))
    }
  }
  const root = dirname(source.entry.file)
  await withCopies(dirname(target.entry.file), async copy => {
    // One logical ID can have several frozen originals; multiple jobs can share one file.
    const paths = new Map<string, string>()
    const directories = assetDirectories({ ...target.project,
      types: [...target.project.types, ...types.copies.values()],
      entities: [...target.project.entities, ...entities.copies.values()],
      sequences: [...target.project.sequences, ...sequences.copies.values()],
      assets: [...target.project.assets, ...assets.copies.values()] })
    async function copyOriginal({ path, folderId, folder }: Asset) {
      if (!paths.has(path)) paths.set(path, await copy(join(root, path), directories.get(folderId ?? `folder:${folder}`)))
      return paths.get(path)!
    }
    let completed = 0
    for (const asset of assets.copies.values()) {
      reportItem(progress, completed++, assets.copies.size)
      transferFolders(asset, sequences.copies, child, entityFolders)
      const path = await copyOriginal(asset)
      if (asset.thumbnail === asset.path) asset.thumbnail = path
      else if (asset.thumbnail) {
        try { asset.thumbnail = await copy(join(root, asset.thumbnail), 'Cache') }
        catch (error) {
          if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
          delete asset.thumbnail
        }
      }
      asset.path = path
      asset.name = basename(path)
      asset.previewKey = randomUUID()
    }
    for (const job of jobs.copies.values()) {
      for (const ref of job.references ?? []) {
        transferFolders(ref, sequences.copies, child, entityFolders)
        ref.path = await copyOriginal(ref)
        ref.name = basename(ref.path)
      }
    }
  })
  target.project.assets.push(...assets.copies.values())
  target.project.types.push(...types.copies.values())
  if (target.project.entityTags) for (const entity of entities.copies.values()) {
    for (const tag of entity.tags ?? []) {
      if (!target.project.entityTags.includes(tag)) target.project.entityTags.push(tag)
      const color = project.entityTagColors?.[tag]
      if (color) (target.project.entityTagColors ??= {})[tag] ??= color
    }
  }
  target.project.entities.push(...entities.copies.values())
  target.project.sequences.push(...sequences.copies.values())
  target.project.jobs.push(...jobs.copies.values())

  // Metadata follows the selected graph; a group or cover never pulls in another original.
  const library = project.library
  if (!library) return
  const next: NonNullable<CreationProject['library']> = target.project.library ?? { ratings: {}, covers: {}, groups: {} }
  for (const [old, asset] of assets.copies) {
    const rating = library.ratings[old]
    if (rating) next.ratings[asset.id] = rating
  }
  for (const group of Object.values(library.groups)) {
    const ids = group.ids.flatMap(id => assets.copies.get(id)?.id ?? [])
    if (ids.length >= 2) next.groups[randomUUID()] = {
      name: group.name, ids, coverId: assets.copies.get(group.coverId)?.id ?? ids[0]
    }
  }
  if (Object.keys(library.covers).length) {
    const folders = new Map(entityFolders)
    for (const [old, entity] of entities.copies) folders.set(`group:entity:${old}`, `group:entity:${entity.id}`)
    for (const [old, type] of typeIds) folders.set(`type:${old}`, `type:${type}`)
    for (const [old, sequence] of sequences.copies) {
      for (const prefix of ['', 'group:', 'outputs:']) folders.set(prefix + videoFolder(old), prefix + videoFolder(sequence.id))
      for (const track of sources(sequences.get(old))) {
        folders.set(clipOutput(old, track.id), clipOutput(sequence.id, child(sequence.id, track.id)))
      }
    }
    const directories = assetDirectories(target.project)
    for (const [folder, old] of Object.entries(library.covers)) {
      const image = assets.copies.get(old)
      const shared = folder.startsWith('folder:') || ['image', 'output:image', 'text', 'group:image', 'group:text', 'video:', 'canvas:', 'entity:'].includes(folder)
      const key = shared ? folder : folders.get(folder)
      if (image && key && directories.has(key)) next.covers[key] ??= image.id
    }
  }
  if (Object.keys(next.ratings).length || Object.keys(next.groups).length || Object.keys(next.covers).length) target.project.library = next
}
