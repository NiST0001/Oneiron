import { dirname, sep } from 'node:path'
import type { Asset, CreationGuard, GenerationInput, GenerationJob, OpenProject, VisualModelSpec } from '../../../shared/creation'
import { downloadedFiles, localRunner, type Runner } from './cli'
import { downloadDirectory, mapRequest, reportPercent, type Mapping, type Result, type VisualKind } from './mapping'
import { checkOptions } from './options'

const routes = [
  ['text_to_image', 'image', 't2i', '文生图'], ['image_to_image', 'image', 'i2i', '参考图生图'],
  ['text_to_video', 'video', 't2v', '文生视频'], ['image_to_video', 'video', 'i2v', '图生视频'],
  ['omni_ref_video', 'video', 'm2v', '全能参考']
] as const

type Argument = { name: string; allowedValues?: string[]; allowed_values?: string[] }
type Model = { model: string; alias?: string; arguments?: Argument[]; inputs?: { name: string }[] }
type Catalog = Record<string, Model[] | { models?: Model[] }>
type Body = {
  availableModels?: Catalog; available_models?: Catalog
  generationId?: string; generation_id?: string; status?: string; progress?: number | string
}

async function command(run: Runner, args: string[], guard: CreationGuard) {
  guard()
  const { stdout, exitCode } = await run(args)
  let reply: { ok: boolean; body?: Body }
  try { reply = JSON.parse(stdout) } catch { throw new Error('可灵 CLI 未返回有效回执，请检查 kling login 登录状态') }
  if (!reply.ok || exitCode !== 0 || !reply.body) throw new Error(`可灵 ${args[0]} 未完成，请核对登录状态、模型参数和账号记录`)
  return reply.body
}

export async function klingCapabilities() {
  try {
    const { stdout, exitCode } = await (await localRunner('kling'))(['--version'])
    if (exitCode !== 0) throw new Error('可灵 CLI 版本读取失败')
    return { available: true, version: stdout.trim(), executable: 'kling' }
  } catch (error) { return { available: false, error: (error as Error).message } }
}

// One model ID can have different arguments and input slots on each command.
function catalog(body: Body, kind: VisualKind, selected?: string) {
  const list = body.availableModels ?? body.available_models
  if (!list) throw new Error('可灵未返回模型目录，请先执行 kling login')
  return routes.flatMap(([tool, output, mode, title]) => {
    const entry = list[tool]
    const models = Array.isArray(entry) ? entry : entry?.models ?? []
    return models.flatMap(item => {
      const model = `${tool}:${item.model}`
      if (kind !== output || !item.model || selected && model !== selected) return []
      const types = mode === 'm2v' ? ['image', 'video', 'audio'].filter(type =>
        !item.inputs?.length || item.inputs.some(i => i.name.startsWith(type))) : mode.startsWith('i') ? ['image'] : []
      const spec: VisualModelSpec = { provider: 'kling', model, mode, name: `${item.alias || item.model} · ${title}`,
        references: { min: types.length ? 1 : 0, max: types.length ? undefined : 0, types: types.map(mediaType => ({ mediaType, min: 0 })) },
        ratios: [], generateAudio: false }
      const fields: Mapping[VisualKind]['fields'] = { prompt: '--prompt' }
      for (const arg of item.arguments ?? []) {
        const values = (arg.allowedValues ?? arg.allowed_values ?? []).map(String)
        const flag = `--${arg.name}`
        switch (arg.name.replace(/[-_]/g, '').toLowerCase()) {
          case 'aspectratio': spec.ratios = values; fields.ratio = flag; break
          case 'imgresolution': case 'videoresolution': case 'resolution':
            spec.resolutions = values; fields.resolution = flag; break
          case 'duration': fields.duration = flag; spec.durations = values.map(Number).filter(n => Number.isInteger(n) && n > 0); break
          case 'enableaudio': fields.generateAudio = flag; spec.generateAudio = true; break
          case 'prompt': case 'model': case 'poll': case 'output': break
          default:
            if (values.length && !item.inputs?.some(i => i.name === arg.name)) (spec.options ??= {})[arg.name] = values
        }
      }
      return [{ tool, item, spec, fields }]
    })
  })
}

export async function klingModels(kind: VisualKind, guard: CreationGuard, model?: string, run?: Runner) {
  return catalog(await command(run ?? await localRunner('kling'), ['who_am_i'], guard), kind, model).map(r => r.spec)
}

export function prepareKling(input: GenerationInput, assets: Asset[], selected?: VisualModelSpec) {
  const route = routes.find(([tool, kind]) => input.kind === kind && input.model?.startsWith(`${tool}:`))
  if (!route) throw new Error('请从可灵目录选择对应生成方式和模型')
  if (input.seed != null || input.quality || input.size) throw new Error('请使用可灵模型目录中的参数')
  if (selected?.provider === 'kling' && selected.model === input.model) checkOptions(input, selected, assets)
  return route[2]
}

function argumentsFor(open: OpenProject, input: GenerationInput, body: Body) {
  if (input.kind === 'audio') throw new Error('声音片段仅供本地编排')
  const route = catalog(body, input.kind, input.model)[0]
  if (!route || !input.model) throw new Error('可灵账号目录已更新，请重新选择模型')
  const { tool, item, spec, fields } = route
  const mapping = { command: tool, fields, references: { image: '--image', video: '--video', audio: '--audio' } }
  const request = mapRequest({ image: mapping, video: mapping }, input, open.project.assets, dirname(open.entry.file))
  prepareKling(input, request.references.map(r => r.asset), spec)
  const args = [tool, '--model', item.model]
  for (const [flag, value] of Object.entries(request.fields)) args.push(`${flag}=${value}`)
  for (const [key, value] of Object.entries(input.options ?? {})) args.push(`--${key}`, value)
  const tail = tool === 'image_to_video' && item.inputs?.some(i => ['tail_image', 'tailImage'].includes(i.name))
  request.references.forEach(({ name, file }, i) => args.push(tail && i === 1 ? '--tailImage' : name, file))
  return args
}

export async function runKling(open: OpenProject, job: GenerationJob, action: 'confirm' | 'status', guard: CreationGuard,
  run?: Runner): Promise<Result> {
  const remote = { ...job.remote }
  const submit = job.status === 'draft' && action === 'confirm'
  if (!submit && !remote.taskId) return { status: 'unknown', error: '缺少可灵任务编号，请核对账号记录' }
  let status: Result['status'] = submit ? 'draft' : 'submitted'
  try {
    const runner = run ?? await localRunner('kling')
    const out = !submit && action === 'confirm' ? await downloadDirectory(open, 'kling') : undefined
    const args = submit ? argumentsFor(open, job.input, await command(runner, ['who_am_i'], guard)) : ['query_tasks', remote.taskId]
    if (out) args.push('--output', out + sep)
    if (submit) status = 'unknown'
    const body = await command(runner, args, guard)
    const id = body.generationId ?? body.generation_id
    if (submit ? !id : id && id !== remote.taskId) throw new Error('请核对可灵原任务编号')
    if (id) remote.taskId = id
    status = 'submitted'
    reportPercent(remote, body.progress)
    const state = body.status?.toLowerCase() ?? ''
    if (['failed', 'error', 'canceled', 'cancelled', 'rejected'].includes(state)) return { status: 'failed', remote, error: '可灵任务失败或已取消' }
    if (!['completed', 'partial_completed', 'succeed', 'succeeded', 'success'].includes(state)) return { status, remote }
    remote.ready = 'true'
    if (!out) return { status, remote }
    const files = await downloadedFiles(out)
    return files.length ? { status, remote, files } : { status, remote, error: '可灵未取回原件，请核对任务' }
  } catch (error) { return { status, remote, error: (error as Error).message } }
}
