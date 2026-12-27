import { expect, test, vi } from 'vitest'
import type { CreationNode, GenerationJob, OpenProject } from '../../../../src/shared/creation'
import { runGeneration } from '../../../../src/main/creation/generation'
import { renderNodeAudio } from '../../../../src/main/creation/nodes-audio'
import { runNodes } from '../../../../src/main/creation/workspace/node-run'

vi.mock('../../../../src/main/creation/generation', () => ({ runGeneration: vi.fn() }))
vi.mock('../../../../src/main/creation/nodes-audio', () => ({ renderNodeAudio: vi.fn() }))

function node(id: string, inputs: string[] = [], kind: CreationNode['kind'] = 'video'): CreationNode {
  return { id, inputs, kind, prompt: id, settings: { provider: 'local' }, x: 0, y: 0 }
}

function fixture(nodes: CreationNode[]) {
  const open: OpenProject = {
    entry: { id: 'p', file: '', name: 'p', openedAt: 0 },
    project: { id: 'p', name: 'p', updatedAt: 0, version: 1, revision: 1, nodes,
      assets: [], entities: [], types: [], sequences: [], jobs: [] }
  }
  const edit = vi.fn(async (_id, revision, _origin, apply) => {
    expect(revision).toBe(open.project.revision)
    await apply(open.project)
    open.project.revision++
    return open
  })
  const ctx = { projects: { edit, open: vi.fn(async () => open) }, guard: vi.fn(), watch: vi.fn(), origin: 'session',
    caller: { directGeneration: true }, present: async (view: OpenProject) => view } as unknown as Parameters<typeof runNodes>[2]
  const run = (...nodeIds: string[]) => runNodes({ op: 'nodes.run', args: { nodeIds, join: true } }, open, ctx)
  return { open, ctx, run, edit }
}

function job(nodeId: string, status: GenerationJob['status']): GenerationJob {
  return { id: `job-${nodeId}`, nodeId, createdAt: 0, status,
    input: { kind: 'video', provider: 'local', prompt: nodeId, assetIds: [] } }
}

test('nodes.run checks the grant, resumes independent branches and never resubmits saved jobs', async () => {
  const { open, ctx, run, edit } = fixture([node('mix', ['v'], 'audio'), node('v'), node('other'),
    node('unknown'), node('failed'), node('unused'), { ...node('pin', ['unused']), assetId: 'original' }])
  open.project.jobs.push(job('unknown', 'unknown'), job('failed', 'failed'))
  open.project.assets.push({ id: 'original', name: 'a', kind: 'video', path: '', updatedAt: 0, folder: '', tags: [] })
  const submit = vi.mocked(runGeneration).mockImplementation(async (_, view, op, args) => {
    expect(op).toBe('generate.submit')
    view.project.jobs.push(job(String(args.nodeId), 'submitted'))
    view.project.revision++
    return view
  })
  const targets = ['mix', 'other', 'unknown', 'failed', 'pin']
  ctx.caller!.directGeneration = false
  await expect(run(...targets)).rejects.toThrow('允许直接生成')
  expect(submit).not.toHaveBeenCalled()
  ctx.caller!.directGeneration = true
  const { nodeRun } = await run(...targets)
  expect(nodeRun).toMatchObject({ status: 'waiting', pending: ['job-v', 'job-other', 'job-unknown'] })
  expect(nodeRun.steps[1]).toMatchObject({ nodeId: 'mix', waitingFor: ['v'] })
  expect(edit).not.toHaveBeenCalled()
  expect((await run(...targets)).nodeRun).toEqual(nodeRun)
  expect(submit.mock.calls.map(call => call[3])).toEqual([{ nodeId: 'v' }, { nodeId: 'other' }])
  expect(ctx.watch).toHaveBeenCalledTimes(2)

  Object.assign(open.project.jobs.find(j => j.nodeId === 'v')!, { status: 'done', outputId: 'video' })
  open.project.assets.push({ ...open.project.assets[0], id: 'video' })
  vi.mocked(renderNodeAudio).mockImplementation(async (view, id, join) => {
    expect(join).toBe(true)
    view.project.nodes!.find(n => n.id === id)!.assetId = 'wav'
  })
  expect((await run('mix')).nodeRun).toMatchObject({ status: 'done', steps: [
    { nodeId: 'v', status: 'reused' }, { nodeId: 'mix', status: 'done', outputId: 'wav' }
  ] })
  expect(edit).toHaveBeenCalledTimes(1)
  expect(submit).toHaveBeenCalledTimes(2)
})

test('nodes.run keeps every pending receipt behind newer drafts and reused outputs', async () => {
  const { open, run } = fixture([node('v', ['unused']), node('unused'), { ...node('pin'), assetId: 'a' }])
  open.project.assets.push({ id: 'a', name: 'a', kind: 'video', path: '', updatedAt: 0, folder: '', tags: [] })
  open.project.jobs.push(job('v', 'submitted'), job('unused', 'unknown'), job('pin', 'submitted'),
    { ...job('v', 'unknown'), id: 'lost' }, { ...job('v', 'draft'), id: 'draft' })
  const submit = vi.mocked(runGeneration).mockReset()
  const { nodeRun } = await run('v', 'pin')
  expect(nodeRun).toMatchObject({ status: 'waiting', pending: ['job-v', 'lost', 'job-pin'], steps: [
    { nodeId: 'v', status: 'unknown', jobId: 'lost' }, { nodeId: 'pin', status: 'reused', outputId: 'a' }
  ] })
  expect(submit).not.toHaveBeenCalled()
})

test('nodes.run reports earlier submissions and reads the committed receipt when a later checkpoint fails', async () => {
  const { open, ctx, run } = fixture([node('a'), node('b'), node('c')])
  const submit = vi.mocked(runGeneration).mockReset().mockImplementationOnce(async () => {
    open.project.jobs.push(job('a', 'submitted'))
    open.project.revision++
    return open
  }).mockImplementationOnce(async () => {
    const committed = structuredClone(open)
    committed.project.jobs.push(job('b', 'unknown'))
    committed.project.revision++
    vi.mocked(ctx.projects.open).mockResolvedValue(committed)
    throw new Error('写入失败')
  })
  const result = await run('a', 'b', 'c')
  expect(result).toMatchObject({ project: { revision: 3 }, nodeRun: {
    status: 'waiting', pending: ['job-a', 'job-b'], steps: [
      { nodeId: 'a', status: 'submitted', jobId: 'job-a' }, { nodeId: 'b', status: 'failed', error: '写入失败' }
    ]
  } })
  expect(submit).toHaveBeenCalledTimes(2)
  expect(ctx.watch).toHaveBeenCalledTimes(1)
})

test('nodes.run propagates lost authorization during submission', async () => {
  const { ctx, run } = fixture([node('a')])
  vi.mocked(runGeneration).mockReset().mockImplementationOnce(async () => {
    vi.mocked(ctx.guard).mockImplementation(() => { throw new Error('已撤回授权') })
    throw new Error('操作中断')
  })
  await expect(run('a')).rejects.toThrow('已撤回授权')
  expect(ctx.projects.open).not.toHaveBeenCalled()
})
