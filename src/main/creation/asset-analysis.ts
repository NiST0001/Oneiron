import { extname } from 'node:path'
import type { OpenProject } from '../../shared/creation'
import { defaultVariant } from './entities'
import { updateTags } from './assets'
import { byId, strings } from './assets/common'
import { jobOutputs, visitDependencies, type Relation } from './project-reports/dependencies'

type Args = Record<string, unknown>

function selection(open: OpenProject, args: Args) {
  const ids = strings(args.ids ?? [args.assetId])
  if (!ids.length) throw new Error('请选择素材')
  return [...new Set(ids)].map(byId(open.project.assets).get)
}

function identity(ref: Relation['from']) {
  if (ref.assetId) return `asset:${ref.assetId}`
  if (ref.entityId) return ref.variantId ? `variant:${ref.entityId}:${ref.variantId}` : `entity:${ref.entityId}`
  if (ref.jobId) return `job:${ref.jobId}`
  if (ref.nodeId) return `node:${ref.nodeId}`
  if (ref.sequenceId) return `sequence:${ref.sequenceId}`
  if (ref.folderId) return `folder:${ref.folderId}`
  if (ref.groupId) return `group:${ref.groupId}`
}

async function graph(open: OpenProject, args: Args) {
  const roots = selection(open, args).map(asset => `asset:${asset.id}`)
  const depth = Number(args.depth ?? 4), direction = args.direction ?? 'both'
  if (!Number.isInteger(depth) || depth < 0) throw new Error('图谱深度须为非负整数')
  if (direction !== 'both' && direction !== 'upstream' && direction !== 'downstream') throw new Error('未知图谱方向')
  type Edge = { from: string; to: string; role: string; location: Relation['from'] }
  const incoming = new Map<string, Edge[]>(), outgoing = new Map<string, Edge[]>()
  const names = new Map<string, string>()
  const defaults = new Map<string, string>()
  const { project } = open
  for (const asset of project.assets) names.set(`asset:${asset.id}`, asset.name)
  for (const entity of project.entities) {
    names.set(`entity:${entity.id}`, entity.name)
    const variant = defaultVariant(entity)
    if (variant) defaults.set(entity.id, variant.id)
    for (const v of entity.variants) names.set(`variant:${entity.id}:${v.id}`, `${entity.name}·${v.name}`)
  }
  for (const job of project.jobs) names.set(`job:${job.id}`, job.input.model ?? job.input.provider)
  for (const seq of project.sequences) names.set(`sequence:${seq.id}`, seq.name)
  for (const node of project.nodes ?? []) names.set(`node:${node.id}`, node.name ?? node.kind)
  function index(map: Map<string, Edge[]>, key: string, edge: Edge) {
    const list = map.get(key)
    if (list) list.push(edge)
    else map.set(key, [edge])
  }
  await visitDependencies(open, ({ from: location, role, label, note, ...ref }) => {
    if (role !== 'relation' && ref.entityId && !ref.variantId) ref.variantId = defaults.get(ref.entityId)
    const owner = identity(location), dependency = identity(ref)
    if (!owner || !dependency) return
    const forward = role === 'relation' || location.jobId && (role === 'output' || role === 'target') || location.nodeId && role === 'audioOutput'
    const edge = { from: forward ? owner : dependency, to: forward ? dependency : owner, role, label, note, location }
    index(incoming, edge.to, edge)
    index(outgoing, edge.from, edge)
  })
  // Traverse each direction independently: a shared input does not make sibling jobs ancestors.
  const edges = new Map<string, Edge>(), distances = new Map<string, number>()
  function walk(map: Map<string, Edge[]>, next: 'from' | 'to') {
    const queue = new Map(roots.map(key => [key, 0]))
    for (const [key, level] of queue) {
      distances.set(key, Math.min(distances.get(key) ?? level, level))
      if (level === depth) continue
      for (const edge of map.get(key) ?? []) {
        edges.set(JSON.stringify(edge), edge)
        if (!queue.has(edge[next])) queue.set(edge[next], level + 1)
      }
    }
  }
  if (direction !== 'downstream') walk(incoming, 'from')
  if (direction !== 'upstream') walk(outgoing, 'to')
  const nodes = [...distances].map(([key, depth]) => ({ key, name: names.get(key), depth }))
  return { roots, direction, depth, nodes, edges: [...edges.values()] }
}

const kindTags = { image: '图片', video: '视频', audio: '音频', text: '文本' }
const rules = ['kind', 'format', 'orientation', 'provider']

function autoTag(open: OpenProject, args: Args) {
  const { project } = open, preview = args.preview === true
  const selected = selection(open, args)
  const enabled = new Set(strings(args.rules ?? rules))
  for (const rule of enabled) if (!rules.includes(rule)) throw new Error(`未知自动标签规则：${rule}`)
  const jobs = new Map(project.jobs.map(job => [job.id, job]))
  const producers = new Map<string, string>()
  if (enabled.has('provider')) for (const [job, ids] of jobOutputs(project)) {
    for (const id of ids) producers.set(id, job)
  }
  const additions = new Map<string, string[]>()
  const changes = selected.map(asset => {
    const reasons: { rule: string; tag: string; evidence: string }[] = []
    function suggest(rule: string, tag: string, evidence: string) {
      if (enabled.has(rule)) reasons.push({ rule, tag, evidence })
    }
    suggest('kind', kindTags[asset.kind], asset.kind)
    const extension = extname(asset.path).slice(1)
    if (extension) suggest('format', extension.toUpperCase(), asset.path)
    const { width, height } = asset
    if (width && height) suggest('orientation', width === height ? '方形' : width > height ? '横版' : '竖版', `${width}×${height}`)
    const jobId = asset.jobId ?? producers.get(asset.id)
    const job = jobId && jobs.get(jobId)
    if (job) suggest('provider', job.input.provider, `job:${job.id} / ${job.input.provider}`)
    const added = [...new Set(reasons.map(r => r.tag))].filter(tag => !asset.tags.includes(tag))
    for (const tag of added) {
      const ids = additions.get(tag) ?? []
      ids.push(asset.id)
      additions.set(tag, ids)
    }
    return { assetId: asset.id, added, reasons }
  })
  if (!preview) for (const [tag, ids] of additions) updateTags(project, { tagAction: 'add', tag, ids }, false)
  return { preview, rules: [...enabled], changes }
}

export async function assetAnalysis(open: OpenProject, op: string, args: Args) {
  if (op === 'assets.graph') return graph(open, args)
  if (op === 'assets.autoTag') return autoTag(open, args)
  throw new Error(`未知素材分析：${op}`)
}
