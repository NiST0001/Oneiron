import { link, mkdtemp, rm } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import type { OpenProject } from '../../shared/creation'
import { packProject } from './archive'
import { trackSelection } from './assets-track'
import { byId, strings } from './assets/common'
import { copyContents } from './assets/transfer'
import { defaultCanvas, reconcileFolders } from './folders'
import { reconcileLibrary } from './library-meta'
import { missingReferences } from './project-reports'
import { jobOutputs, visitDependencies, type Relation } from './project-reports/dependencies'

// Keep source IDs for inline references in text files. The archive renews job IDs
// and drops service identities; unpacking assigns the new project ID.
async function selection(open: OpenProject, args: Record<string, unknown>): Promise<OpenProject> {
  if (args.trackId !== undefined) open = trackSelection(open, args)
  const { project } = open
  const tables = {
    assetId: project.assets, entityId: project.entities, sequenceId: project.sequences,
    nodeId: project.nodes ?? [], jobId: project.jobs
  }
  const keys = Object.keys(tables) as (keyof typeof tables)[]
  const roots = new Set<string>()
  let scoped = false
  for (const key of keys) {
    const ids = args[`${key}s`]
    if (ids === undefined && args[key] === undefined) continue
    scoped = true
    const { get } = byId<{ id: string }>(tables[key])
    for (const id of strings(ids ?? [args[key]])) roots.add(`${key}:${get(id).id}`)
  }
  if (args.canvasIds !== undefined || args.canvasId !== undefined) {
    scoped = true
    const { get } = byId(project.nodeCanvases ?? [defaultCanvas])
    for (const id of strings(args.canvasIds ?? [args.canvasId])) roots.add(`canvasId:${get(id).id}`)
  }
  if (!scoped) return open
  if (!roots.size) throw new Error('请选择要收集的工程资源')

  const graph = new Map<string, string[]>()
  function add(from: string, to: string) {
    const edges = graph.get(from) ?? []
    edges.push(to)
    graph.set(from, edges)
  }
  function keyOf(item: Relation['from']) {
    const key = keys.find(k => item[k] !== undefined)
    return key && `${key}:${item[key]}`
  }
  await visitDependencies(open, edge => {
    const from = keyOf(edge.from), to = keyOf(edge)
    if (from && to) {
      add(from, to)
      if (edge.role === 'audioOutput') add(to, from)
    }
  })
  for (const [job, outputs] of jobOutputs(project)) {
    for (const id of outputs) add(`assetId:${id}`, `jobId:${job}`)
  }
  for (const node of project.nodes ?? []) add(`canvasId:${node.canvasId ?? defaultCanvas.id}`, `nodeId:${node.id}`)
  // Set iteration includes newly reached vertices; cycles stop at the first visit.
  for (const key of roots) for (const next of graph.get(key) ?? []) roots.add(next)
  const nodes = project.nodes?.filter(n => roots.has(`nodeId:${n.id}`))
  for (const node of nodes ?? []) roots.add(`canvasId:${node.canvasId ?? defaultCanvas.id}`)
  const selected = {
    ...project, nodes,
    assets: project.assets.filter(a => roots.has(`assetId:${a.id}`)),
    entities: project.entities.filter(e => roots.has(`entityId:${e.id}`)),
    sequences: project.sequences.filter(s => roots.has(`sequenceId:${s.id}`)),
    jobs: project.jobs.filter(j => roots.has(`jobId:${j.id}`)),
    nodeCanvases: project.nodeCanvases?.filter(c => roots.has(`canvasId:${c.id}`)),
    nodeFolders: project.nodeFolders?.filter(f => roots.has(`canvasId:${f.canvasId ?? defaultCanvas.id}`)),
    retainedOutputs: project.retainedOutputs?.filter(o => roots.has(`canvasId:${o.canvasId}`))
  }
  if (!selected.nodeCanvases?.length) delete selected.nodeCanvases
  reconcileFolders(selected)
  reconcileLibrary(selected)
  return { ...open, project: selected }
}

export async function projectCollect(open: OpenProject, op: string, args: Record<string, unknown>, guard: () => void) {
  const source = await selection(open, args)
  const collecting = op === 'project.collect'
  if (collecting && (args.jobIds !== undefined || args.jobId !== undefined) && source.project.jobs.some(j => j.status !== 'done')) {
    throw new Error('工程包只收集已完成任务')
  }
  // Check the same finished recipes and frozen originals that packProject will publish.
  const project = collecting ? copyContents(source.project, false) : source.project
  const { id: projectId, revision, assets, entities, sequences, nodes, jobs } = project
  const { missing } = await missingReferences({ ...source, project }, collecting)
  const report = {
    projectId, revision, valid: !missing.length, missing,
    counts: { assets: assets.length, entities: entities.length, sequences: sequences.length,
      nodes: nodes?.length ?? 0, jobs: jobs.length }
  }
  if (op === 'project.validate') return report
  if (op !== 'project.collect') throw new Error(`未知工程操作：${op}`)
  if (!report.valid) throw new Error(`所选范围有 ${missing.length} 处缺失，请先用 project.validate 查看`)
  if (typeof args.file !== 'string' || !args.file.trim()) throw new Error('请指定新工程包文件路径 file')
  const file = resolve(args.file)
  guard()
  const staging = await mkdtemp(join(dirname(file), '.oneiron-collect-'))
  try {
    const packed = join(staging, 'project.oneironpack')
    await packProject(source, packed, guard)
    guard()
    await link(packed, file)
    return { ...report, file }
  } finally { await rm(staging, { recursive: true, force: true }) }
}
