import { stat } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import type { Asset, CreationProject, OpenProject } from '../../shared/creation'
import { sources } from './lanes'
import { absent, firstById, jobOutputs, visitDependencies, type Relation } from './project-reports/dependencies'

function sequenceIndex(project: CreationProject) {
  return new Map(project.sequences.map(sequence => [sequence.id, {
    name: sequence.name, tracks: firstById(sources(sequence))
  }]))
}

function searchJobs(project: CreationProject, args: Record<string, unknown>) {
  const words = String(args.query ?? '').toLowerCase().split(/\s+/).filter(Boolean)
  const results = jobOutputs(project)
  const sequences = sequenceIndex(project)
  const nodes = words.length ? new Map(project.nodes?.map(n => [n.id, n.name])) : undefined
  const jobs = project.jobs.flatMap(job => {
    const { id, status, createdAt, input, remote, clipName, nodeId, canvasId } = job
    const { provider, kind, model, sequenceId, trackId, prompt, assetIds } = input
    const filters = { status, provider, kind, model, sequenceId, trackId, nodeId, canvasId, jobId: id }
    if (Object.entries(filters).some(([key, value]) => args[key] !== undefined && args[key] !== value)) return []
    const outputs = results.get(id)!
    if (typeof args.assetId === 'string' && !assetIds.includes(args.assetId) && !outputs.has(args.assetId)) return []
    const outputIds = [...outputs]
    const sequence = sequenceId && sequences.get(sequenceId)
    const currentClipName = sequence && (trackId === undefined ? undefined : sequence.tracks.get(trackId)?.name)
    if (words.length) {
      const fields = [id, clipName, currentClipName, sequence && sequence.name, nodeId && nodes?.get(nodeId),
        prompt, job.draft?.prompt, model, provider, remote?.requestedModel, remote?.taskId, remote?.threadId, remote?.runId,
        remote?.generationId, ...assetIds, ...outputIds].join('\n').toLowerCase()
      if (!words.every(word => fields.includes(word))) return []
    }
    return [{ id, createdAt, status, kind, provider, model, sequenceId, trackId, clipName, currentClipName,
      nodeId, canvasId, prompt, assetIds, outputIds }]
  }).sort((a, b) => b.createdAt - a.createdAt)
  const offset = Number(args.offset ?? 0)
  return { total: jobs.length, jobs: jobs.slice(offset, args.limit === undefined ? undefined : offset + Number(args.limit)) }
}

// Only incoming references count: owning media or variants alone does not make an entity used.
export async function unusedEntityIds(open: OpenProject): Promise<Set<string>> {
  const unused = new Set(open.project.entities.map(e => e.id))
  await visitDependencies(open, edge => { if (edge.entityId) unused.delete(edge.entityId) })
  return unused
}

export async function missingReferences(open: OpenProject, archive = false) {
  const { project } = open
  const entities = new Map(project.entities.map(e => [e.id, new Set(e.variants.map(v => v.id))]))
  const sequences = sequenceIndex(project)
  const nodes = new Set(project.nodes?.map(n => n.id))
  const assets = new Map(project.assets.map(a => [a.id, a]))
  const deleted = new Map(project.deletedAssets?.map(a => [a.id, a.name]))
  const missing: (Relation & { name?: string })[] = []
  const files = new Map<string, boolean>()
  const root = dirname(open.entry.file)
  async function present(item: Asset) {
    if (!files.has(item.path)) {
      const info = await stat(join(root, item.path)).catch(error => {
        if (!absent(error)) throw error
        return undefined
      })
      files.set(item.path, info?.isFile() ?? false)
    }
    return files.get(item.path)
  }
  const referenced = new Set<string>()
  const candidates: { edge: Relation; item?: Asset }[] = []
  await visitDependencies(open, (edge, snapshot) => {
    const { assetId, entityId, variantId, nodeId, sequenceId, trackId } = edge
    if (assetId) {
      const original = assets.get(assetId)
      const item = snapshot ?? original
      if (item?.path === original?.path) referenced.add(assetId)
      candidates.push({ edge, item })
    } else if (entityId) {
      const variants = entities.get(entityId)
      if (!variants || (variantId && !variants.has(variantId))) candidates.push({ edge })
    } else if (sequenceId) {
      const sequence = sequences.get(sequenceId)
      if (!sequence || (trackId && !sequence.tracks.has(trackId))) candidates.push({ edge })
    } else if (edge.token || (nodeId && !nodes.has(nodeId))) {
      // Finished prompts retain historical cast labels after a merge; media still needs its original.
      if (archive && edge.from.jobId && edge.role === 'entityMention') return
      candidates.push({ edge })
    }
  })
  for (const { edge, item } of candidates) {
    if (!edge.assetId) missing.push(edge)
    else if (!item || !await present(item)) missing.push({ ...edge, name: item?.name ?? deleted.get(edge.assetId) })
  }
  for (const item of project.assets) if (!referenced.has(item.id) && !await present(item)) {
    missing.push({ from: {}, role: 'original', assetId: item.id, name: item.name })
  }
  return { missing }
}

export async function projectReport(open: OpenProject, op: string, args: Record<string, unknown>) {
  switch (op) {
    case 'jobs.search': return searchJobs(open.project, args)
    case 'project.missing': return missingReferences(open)
    case 'project.dependencies': {
      const dependencies: Relation[] = []
      await visitDependencies(open, edge => dependencies.push(edge))
      return { dependencies }
    }
    case 'assets.relations':
    case 'entities.relations': {
      const key = op === 'assets.relations' ? 'assetId' : 'entityId'
      const id = args[key] ?? args.id
      const relations: Relation[] = []
      await visitDependencies(open, edge => {
        if (id === undefined ? edge[key] || edge.from[key] : edge[key] === id || edge.from[key] === id) relations.push(edge)
      })
      return { relations }
    }
    case 'assets.unused': {
      const used = new Set<string>()
      await visitDependencies(open, edge => { if (edge.assetId) used.add(edge.assetId) })
      return { assets: open.project.assets.filter(a => !used.has(a.id)).map(({ id, name, kind }) => ({ id, name, kind })) }
    }
    default: throw new Error(`未知工程查询：${op}`)
  }
}
