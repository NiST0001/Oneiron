import { expect, it } from 'vitest'
import { nodeOrder, nodeTools } from '../../../../src/main/creation/node-tools'
import { editNodes, findNode } from '../../../../src/main/creation/nodes'
import type { OpenProject } from '../../../../src/shared/creation'

function graph() {
  const open: OpenProject = {
    entry: { id: 'p', name: '图', file: '', openedAt: 0 },
    project: { version: 1, id: 'p', name: '图', updatedAt: 0, revision: 1, assets: [], jobs: [], entities: [], types: [], sequences: [] }
  }
  editNodes(open.project, [
    { op: 'canvas.add', id: 'other', name: '新画布' },
    ...['out', 'a', 'b', 'root'].map(id => ({ op: 'add', kind: 'audio', id, x: 0, y: 0 })),
    { op: 'set', id: 'a', inputs: ['root'] }, { op: 'set', id: 'b', inputs: ['root'] },
    { op: 'set', id: 'out', inputs: ['b', 'a'], prompt: '合成' },
    { op: 'move', id: 'b', x: 5, y: 0, width: 300, height: 250 }
  ])
  findNode(open.project, 'b').audioOutputs = [{ assetId: 'old', createdAt: 1 }]
  return open
}

it('只读依赖与执行共用输入顺序，共享上游只出现一次', () => {
  const open = graph()
  const before = structuredClone(open)
  const order = ['root', 'b', 'a', 'out']
  expect(nodeOrder(open.project, { nodeIds: ['out', 'b'] })).toEqual(order)
  expect(nodeTools(open, 'nodes.dependencies', { nodeId: 'out' })).toMatchObject({ order })
  expect(open).toEqual(before)
})

it('布局按依赖分列并为已调整的尺寸让位', () => {
  const open = graph()
  nodeTools(open, 'nodes.layout', { canvasId: 'default', gapX: 20, gapY: 10 })
  const [out, a, b, root] = open.project.nodes!
  expect(a.x).toBe(b.x)
  expect(a.y - b.y).toBe(260)
  expect(out.x - b.x).toBe(320)
  expect(root.x).toBeLessThan(a.x)
})

it('复制保留外部输入，模板仅重建内部连线，两者均跳过历史', () => {
  const open = graph()
  const { project } = open
  const nodeIds = ['out', 'b']
  const before = structuredClone(open)
  const exported = nodeTools(open, 'nodes.template', { action: 'export', nodeIds })
  expect(open).toEqual(before)
  for (const duplicate of [true, false]) {
    const report = duplicate ? nodeTools(open, 'nodes.duplicate', { nodeIds, dx: 15 })
      : nodeTools(open, 'nodes.template', { ...exported, action: 'instantiate', canvasId: 'other', dx: 15 })
    if (!('idMap' in report)) throw new Error('缺少节点映射')
    const { out, b } = report.idMap
    expect(findNode(project, out)).toMatchObject({ inputs: duplicate ? [b, 'a'] : [b], prompt: '合成' })
    expect(findNode(project, b)).toMatchObject({ x: 20, width: 300, height: 250 })
    expect(findNode(project, b).audioOutputs).toBeUndefined()
    if (!duplicate) expect(findNode(project, out).canvasId).toBe('other')
  }
})
