import type { CreationCommand, GenerationJob, OpenProject } from '../../../shared/creation'
import { nodeOrder } from '../node-tools'
import { findNode, nodeOutputs } from '../nodes'
import type { generate } from './generation'

type Step = {
  nodeId: string
  status: GenerationJob['status'] | 'reused' | 'blocked'
  outputId?: string
  jobId?: string
  error?: string
  waitingFor?: string[]
}

function pendingJob(job: GenerationJob) {
  return job.status === 'submitted' || job.status === 'unknown'
}

function ledger(jobs: GenerationJob[]) {
  const latest = new Map<string, GenerationJob>()
  const active = new Map<string, GenerationJob[]>()
  for (const job of jobs) {
    if (!job.nodeId) continue
    latest.set(job.nodeId, job)
    if (pendingJob(job)) {
      const list = active.get(job.nodeId) ?? []
      list.push(job)
      active.set(job.nodeId, list)
    }
  }
  return { latest, active }
}

export async function runNodes({ args }: CreationCommand, open: OpenProject,
  { projects, origin, guard, present, caller, watch }: Parameters<typeof generate>[2]) {
  if (!caller?.directGeneration) throw new Error('请在本工程「协作授权」为当前会话或智能体开启「允许直接生成」')
  const steps: Step[] = []
  const outputs = nodeOutputs(open.project)
  const assets = new Set(open.project.assets.map(a => a.id))
  let saved = ledger(open.project.jobs)

  // A completed or already submitted target needs no further upstream work.
  const nodes = open.project.nodes?.map(node => outputs[node.id] || saved.latest.has(node.id) ? { ...node, inputs: [] } : node)
  const order = nodeOrder({ ...open.project, nodes }, args)

  // Resume from the saved output and job ledger. Only an explicit single-node
  // submission can request a new take, including after a failure or lost receipt.
  async function run(nodeId: string) {
    const node = findNode(open.project, nodeId)
    const outputId = outputs[nodeId]
    if (outputId) {
      steps.push(assets.has(outputId) ? { nodeId, status: 'reused', outputId }
        : { nodeId, status: 'blocked', outputId, error: '请重新关联节点输出素材' })
      return
    }
    let job = saved.active.get(nodeId)?.at(-1) ?? saved.latest.get(nodeId)
    if (!job) {
      const waitingFor = node.inputs.filter(id => !assets.has(outputs[id]))
      if (waitingFor.length) {
        steps.push({ nodeId, status: 'blocked', waitingFor })
        return
      }
      if (node.kind === 'audio') {
        if (!node.inputs.length) {
          steps.push({ nodeId, status: 'blocked', error: '请连接音频或有声视频，或选择已有音频' })
          return
        }
        const { renderNodeAudio } = await import('../nodes-audio')
        const { entry, project } = open
        open = await projects.edit(entry.id, project.revision, origin, draft =>
          renderNodeAudio({ entry, project: draft }, nodeId, args.join === true, guard), guard)
        const outputId = findNode(open.project, nodeId).assetId!
        outputs[nodeId] = outputId
        assets.add(outputId)
        steps.push({ nodeId, status: 'done', outputId })
        return
      }
      const { runGeneration } = await import('../generation')
      open = await runGeneration(projects, open, 'generate.submit', { nodeId }, origin, guard)
      job = open.project.jobs.at(-1)!
      if (pendingJob(job)) saved.active.set(nodeId, [job])
      watch?.(job)
      if (job.status === 'done' && job.outputId) {
        outputs[nodeId] = job.outputId
        assets.add(job.outputId)
      }
    }
    steps.push({ nodeId, status: job.status, jobId: job.id, outputId: job.outputId, error: job.error })
  }
  for (const nodeId of order) {
    guard()
    try { await run(nodeId) }
    catch (error) {
      guard()
      // A submit can persist its unknown receipt before the final checkpoint fails.
      let reason = error instanceof Error ? error.message : String(error)
      try {
        open = await projects.open(open.entry.id)
        saved = ledger(open.project.jobs)
      } catch (readError) {
        reason += `；重读工程失败，以下为上次确认的修订：${readError}`
      }
      steps.push({ nodeId, status: 'failed', error: reason })
      break
    }
  }
  guard()
  const pending = order.flatMap(id => saved.active.get(id)?.map(job => job.id) ?? [])
  const status = pending.length ? 'waiting' : steps.every(s => s.status === 'reused' || s.status === 'done') ? 'done' : 'blocked'
  return { ...await present(open), nodeRun: { status, steps, pending } }
}
