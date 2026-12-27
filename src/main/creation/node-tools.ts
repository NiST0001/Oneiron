import { randomUUID } from 'node:crypto'
import type { CreationNode, CreationProject, OpenProject } from '../../shared/creation'
import { byId, strings } from './assets/common'
import { defaultCanvas } from './folders'
import { editNodes, nodeOutputs } from './nodes'

type Args = Record<string, unknown>
const canvasOf = (node: CreationNode) => node.canvasId ?? defaultCanvas.id

function selection(project: CreationProject, args: Args) {
  const nodes = byId(project.nodes ?? [])
  const requested = args.nodeIds ?? args.ids ?? (args.nodeId === undefined ? undefined : [args.nodeId])
  const targets = requested === undefined
    ? (project.nodes ?? []).filter(n => canvasOf(n) === args.canvasId)
    : [...new Set(strings(requested))].map(nodes.get)
  if (!targets.length) throw new Error('请选择节点或有节点的画布')
  const canvasId = args.canvasId ?? canvasOf(targets[0])
  if (targets.some(n => canvasOf(n) !== canvasId)) throw new Error('请选择同一画布的节点')
  return { targets, nodes }
}

// Postorder follows the user's input order, including shared inputs only once.
function ordered({ targets, nodes }: ReturnType<typeof selection>) {
  const result = new Map<string, CreationNode>()
  const visiting = new Set<string>()
  for (const target of targets) {
    const stack = [{ node: target, next: 0 }]
    while (stack.length) {
      const frame = stack[stack.length - 1]
      const { node } = frame
      visiting.add(node.id)
      if (frame.next < node.inputs.length) {
        const id = node.inputs[frame.next++]
        if (visiting.has(id)) throw new Error('节点连线形成循环')
        if (!result.has(id)) stack.push({ node: nodes.get(id), next: 0 })
      } else {
        result.set(node.id, node)
        visiting.delete(node.id)
        stack.pop()
      }
    }
  }
  return [...result.values()]
}

/** nodeId, nodeIds (alias ids), or canvasId. Includes all upstream nodes and the targets. */
export function nodeOrder(project: CreationProject, args: Args): string[] {
  return ordered(selection(project, args)).map(node => node.id)
}

function layout(project: CreationProject, nodes: CreationNode[], args: Args) {
  const levels = new Map<string, number>()
  const widths = new Map<number, number>()
  for (const node of nodes) {
    const level = node.inputs.reduce((max, id) => Math.max(max, (levels.get(id) ?? -1) + 1), 0)
    levels.set(node.id, level)
    widths.set(level, Math.max(widths.get(level) ?? 0, node.width ?? 212))
  }
  const columns = [Number(args.x ?? 0)]
  for (let i = 1; i < widths.size; i++) columns.push(columns[i - 1] + widths.get(i - 1)! + Number(args.gapX ?? 64))
  const rows = new Map<string, number>()
  const moves = nodes.map(node => {
    const level = levels.get(node.id)!
    const key = `${level}:${node.folderId ?? ''}`
    const y = rows.get(key) ?? Number(args.y ?? 0)
    rows.set(key, y + (node.height ?? 176) + Number(args.gapY ?? 40))
    return { op: 'move', id: node.id, x: columns[level], y }
  })
  editNodes(project, moves)
  return { moves }
}

// Templates describe a flat subgraph. Only the duplicate gesture keeps external inputs and folders.
function instantiate(project: CreationProject, source: CreationNode[], args: Args, duplicate: boolean) {
  const ids = new Map(source.map(n => [n.id, randomUUID()]))
  const offset = (axis: 'x' | 'y') => typeof args[axis] === 'number'
    ? args[axis] - source.reduce((min, node) => Math.min(min, node[axis]), Infinity)
    : Number(args[`d${axis}`] ?? (duplicate ? 32 : 0))
  const dx = offset('x')
  const dy = offset('y')
  const edits = source.map(n => ({
    op: 'add', id: ids.get(n.id), kind: n.kind, name: n.name, x: n.x + dx, y: n.y + dy,
    canvasId: duplicate ? canvasOf(n) : args.canvasId, folderId: args.folderId ?? (duplicate ? n.folderId : undefined)
  }))
  const configure = source.flatMap(n => {
    const id = ids.get(n.id)
    const inputs = n.inputs.map(input => {
      const mapped = ids.get(input)
      if (!mapped && !duplicate) throw new Error(`模板缺少输入节点：${input}`)
      return mapped ?? input
    })
    return [
      { op: 'set', id, inputs, prompt: n.prompt, settings: structuredClone(n.settings), assetId: n.assetId },
      ...(n.width !== undefined && n.height !== undefined
        ? [{ op: 'move', id, x: n.x + dx, y: n.y + dy, width: n.width, height: n.height }] : [])
    ]
  })
  editNodes(project, [...edits, ...configure])
  return { idMap: Object.fromEntries(ids), nodeIds: [...ids.values()] }
}

export function nodeTools({ project }: OpenProject, op: string, args: Args) {
  if (op === 'nodes.template' && args.action === 'instantiate') {
    const template = args.template as { nodes: CreationNode[] }
    return instantiate(project, template.nodes, args, false)
  }
  const selected = selection(project, args)
  if (op === 'nodes.dependencies') {
    const outputs = nodeOutputs(project)
    const nodes = ordered(selected).map(({ id, inputs, kind }) => ({ id, kind, inputs: [...inputs], outputId: outputs[id] }))
    return { order: nodes.map(n => n.id), nodes }
  }
  const ids = new Set(selected.targets.map(n => n.id))
  if (op === 'nodes.layout') return layout(project, ordered(selected).filter(n => ids.has(n.id)), args)
  if (op === 'nodes.duplicate') return instantiate(project, selected.targets, args, true)
  if (op === 'nodes.template' && args.action === 'export') {
    const nodes = selected.targets.map(({ canvasId, folderId, audioOutputs, ...node }) => ({
      ...node, inputs: node.inputs.filter(id => ids.has(id))
    }))
    return { template: { nodes: structuredClone(nodes) } }
  }
  throw new Error('请选择节点操作或模板导出、实例化')
}
