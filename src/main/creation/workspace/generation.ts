import type { CreationCommand, CreationGrant, CreationGuard, GenerationJob, OpenProject } from '../../../shared/creation'
import { deleteAssets } from '../assets'
import type { CreationProjects } from '../projects'
import type { Present } from './present'

interface GenerationContext {
  projects: CreationProjects
  origin: string
  guard: CreationGuard
  present: Present
  caller?: CreationGrant
  watch?: (job: GenerationJob) => void
}

export async function generate({ op, args }: CreationCommand, open: OpenProject,
  { projects, origin, guard, present, caller, watch }: GenerationContext) {
  if (op === 'generate.submit' && caller?.directGeneration !== true) {
    throw new Error('请在本工程「协作授权」为当前会话或智能体开启「允许直接生成」，或使用 generate.prepare 创建草案')
  }
  const { runGeneration } = await import('../generation')
  const result = await runGeneration(projects, open, op, args, origin, guard)
  const job = (op === 'generate.confirm' || op === 'generate.submit') && result.project.jobs.length > open.project.jobs.length
    ? result.project.jobs.at(-1) : undefined
  if (job) watch?.(job)
  const kind = job?.input.kind === 'image' ? '图像' : '视频'
  const notice = job && (job.error ?? (job.status === 'done' ? `已生成${kind}并加入素材库`
    : job.input.kind === 'image' ? undefined : '已提交视频生成，可在「生成任务」查看进度。'))
  const view = await present(result, notice)
  return args.image && job?.outputId ? { ...view, imageOutputId: job.outputId } : view
}

export function historySelection(open: OpenProject, args: CreationCommand['args']) {
  const { project } = open
  const job = project.jobs.find(j => j.id === args.id)
  const node = project.nodes?.find(n => n.id === (job?.nodeId ?? args.nodeId))
  if (job ? !['done', 'failed'].includes(job.status) :
    !node?.audioOutputs?.some(t => t.assetId === args.assetId)) throw new Error('请选择已结束的历史记录')
  const ids = new Set<string>()
  if (job?.nodeId) {
    const outputs = new Set(job.outputIds)
    for (const a of project.assets) {
      if (a.jobId === job.id || outputs.has(a.id) || job.outputId === a.id) ids.add(a.id)
    }
  } else if (!job) ids.add(String(args.assetId))
  const remaining: string[] = []
  if (job && args.assetId !== undefined) {
    if (typeof args.assetId !== 'string' || !ids.has(args.assetId)) throw new Error('请重新选择节点结果')
    for (const key of job.outputIds ?? ids) if (key !== args.assetId && ids.has(key)) remaining.push(key)
    ids.clear()
    ids.add(args.assetId)
  }
  const files = project.assets.filter(a => ids.has(a.id)).map(a => a.id)
  return { files, job, node, ids, remaining }
}

export async function deleteHistory(open: OpenProject, args: CreationCommand['args']) {
  const { project } = open
  const { files, job, node, ids, remaining } = historySelection(open, args)
  const notice = files.length ? await deleteAssets(open, files) : undefined
  if (node?.assetId && ids.has(node.assetId) && !project.assets.some(a => a.id === node.assetId)) delete node.assetId
  if (!notice) {
    if (job && remaining.length) {
      job.outputIds = remaining
      job.outputId = remaining[0]
    } else if (job) {
      project.jobs = project.jobs.filter(j => j !== job)
      for (const asset of project.assets) if (asset.jobId === job.id) delete asset.jobId
    } else if (node) node.audioOutputs = node.audioOutputs?.filter(t => t.assetId !== args.assetId)
  }
  return notice
}
