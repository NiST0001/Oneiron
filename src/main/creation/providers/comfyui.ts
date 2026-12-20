import { randomUUID } from 'node:crypto'
import { openAsBlob } from 'node:fs'
import { readdir, readFile, writeFile, unlink } from 'node:fs/promises'
import { extname, join } from 'node:path'
import { receipt } from './commands'
import { downloadDirectory } from './mapping'
import type { VisualKind } from './mapping'
import { ServiceError, spec, validate, type Service } from './services'

interface Node { class_type: string; inputs: Record<string, unknown>; _meta?: { title?: string } }
type Graph = Record<string, Node>
interface FileInfo { filename: string; subfolder: string; type: string }
interface History {
  status: { status_str: string; completed: boolean }
  outputs: Record<string, { images?: FileInfo[]; videos?: FileInfo[]; gifs?: FileInfo[] }>
}
const endpoint = () => (process.env.ONEIRON_COMFYUI_URL || 'http://127.0.0.1:8188').replace(/\/$/, '')
const title = (node: Node) => node._meta?.title?.trim()

// Only the local configuration supplies a graph. A project stores its catalog ID, not executable nodes.
export function workflow(model: string, graph: Graph) {
  const nodes = Object.entries(graph)
  if (Array.isArray(graph.nodes)) throw new ServiceError(`${model}：请从 ComfyUI 导出 API 格式`)
  const marked = nodes.filter(([, n]) => title(n) === 'Oneiron Output')
  const outputs = marked.length ? marked : nodes.filter(([, n]) => ['SaveImage', 'SaveVideo', 'VHS_VideoCombine'].includes(n.class_type))
  if (outputs.length !== 1) throw new ServiceError(`${model}：请将一个保存节点命名为 Oneiron Output`)
  const [output, node] = outputs[0]
  const video = node.class_type === 'SaveVideo' || node.class_type === 'VHS_VideoCombine'
  if (!video && node.class_type !== 'SaveImage') throw new ServiceError(`${model}：请选择 SaveImage、SaveVideo 或 VHS_VideoCombine 输出`)
  const images = nodes.filter(([, n]) => n.class_type === 'LoadImage' && title(n) === 'Oneiron Image')
  if (images.length > 1) throw new ServiceError(`${model}：仅支持一个 Oneiron Image 输入`)
  const prompts = nodes.filter(([, n]) => typeof n.inputs?.text === 'string' &&
    (title(n) === 'Oneiron Prompt' || n.inputs.text.includes('{{prompt}}')))
  if (!prompts.length) throw new ServiceError(`${model}：请在正向提示词中写入 {{prompt}}`)
  const mode = video ? images.length ? 'i2v' : 't2v' : images.length ? 'i2i' : 't2i'
  const route = spec('comfyui', model, model.slice(0, -5), mode)
  const samplers = nodes.filter(([, n]) => n.class_type === 'KSampler')
  const sampler = samplers.find(([, n]) => title(n) === 'Oneiron Sampler')?.[1]
    ?? (samplers.length === 1 ? samplers[0][1] : undefined)
  if (sampler) {
    const choices = { steps: [10, 15, 20, 25, 30, 40, 50, 60], cfg: [1, 2, 3, 3.5, 4, 5, 6, 7, 7.5, 8, 10, 12],
      denoise: [0.1, 0.2, 0.35, 0.5, 0.65, 0.75, 0.85, 1],
      sampler_name: ['euler', 'euler_ancestral', 'heun', 'dpmpp_2m', 'dpmpp_2m_sde', 'ddim'],
      scheduler: ['normal', 'karras', 'exponential', 'simple', 'sgm_uniform'] }
    if (typeof sampler.inputs.seed === 'number') route.seedRange = [0, Number.MAX_SAFE_INTEGER]
    for (const [key, values] of Object.entries(choices)) {
      const current = sampler.inputs[key]
      if (typeof current !== 'string' && typeof current !== 'number') continue
      ;(route.options ??= {})[key] = [...new Set([String(current), ...values.map(String)])]
      ;(route.defaults ??= {})[key] = String(current)
    }
  }
  return { route, output, apply(prompt: string, image?: string, duration?: number, options?: Record<string, string>, seed?: number) {
    if (sampler) {
      if (seed != null && route.seedRange) sampler.inputs.seed = seed
      for (const [key, value] of Object.entries(options ?? {})) {
        if (route.options?.[key]) sampler.inputs[key] = typeof sampler.inputs[key] === 'number' ? Number(value) : value
      }
    }
    for (const [, n] of nodes) {
      if (n.inputs?.seconds === '{{seconds}}') n.inputs.seconds = duration ?? 5
      if (n.inputs?.value === '{{seconds}}') n.inputs.value = duration ?? 5
    }
    for (const [, n] of prompts) {
      const text = String(n.inputs.text)
      n.inputs.text = text.includes('{{prompt}}') ? text.replaceAll('{{prompt}}', () => prompt) : prompt
    }
    if (image) images[0][1].inputs.image = image
    return graph
  } }
}

async function workflows(model?: string) {
  const dir = process.env.ONEIRON_COMFYUI_DIR
  if (!dir) throw new ServiceError('请设置 ONEIRON_COMFYUI_DIR，放入 ComfyUI 导出的 API 工作流后重启')
  const names = (await readdir(dir)).filter(name => name.endsWith('.json') && (!model || name === model)).sort()
  const routes: ReturnType<typeof workflow>[] = []
  let issue: unknown
  for (const name of names) {
    try { routes.push(workflow(name, JSON.parse(await readFile(join(dir, name), 'utf8')))) }
    catch (error) { issue = error instanceof ServiceError ? error : new ServiceError(`${name}：请检查 API 工作流 JSON`) }
  }
  if (!routes.length) throw issue ?? new ServiceError('未找到 ComfyUI API 工作流，请检查目录或刷新模型')
  return routes
}
export async function comfyModels(kind: VisualKind, model?: string, provider: 'comfyui' | 'comfyui-cli' = 'comfyui') {
  return (await workflows(model)).map(w => ({ ...w.route, provider })).filter(s => s.mode.endsWith(kind === 'video' ? '2v' : '2i'))
}

export const comfyui: Service = async r => {
  const base = endpoint()
  if (r.submit) {
    const [flow] = await workflows(r.input.model)
    validate(r.input, r.assets, { ...flow.route, provider: r.input.provider as 'comfyui' | 'comfyui-cli' })
    let image: string | undefined
    if (r.paths.length) {
      const [path] = r.paths
      const form = new FormData()
      form.set('image', await openAsBlob(path), `oneiron-${randomUUID()}${extname(path)}`)
      r.guard()
      const response = await fetch(`${base}/upload/image`, { method: 'POST', body: form })
      if (!response.ok) throw new ServiceError(`ComfyUI 参考图上传失败：HTTP ${response.status}`)
      const file = await response.json() as { name: string; subfolder?: string }
      image = file.subfolder ? `${file.subfolder}/${file.name}` : file.name
    }
    const prompt = flow.apply(r.input.prompt, image, r.input.duration, r.input.options, r.input.seed)
    if (r.input.provider === 'comfyui-cli') {
      const url = new URL(base)
      if (url.protocol !== 'http:' || url.pathname !== '/') throw new ServiceError('comfy run 请使用 http://主机:端口')
      const file = join(await downloadDirectory(r.open, r.input.provider), 'workflow.json')
      await writeFile(file, JSON.stringify(prompt))
      try {
        const task = await receipt<{ data: { prompt_id: string } }>(r, ['--json', '--where', 'local', 'run',
          '--workflow', file, '--host', url.hostname, '--port', url.port || '80', '--no-notify'], true)
        r.remote.output = flow.output
        return r.accepted(task.data.prompt_id)
      } finally { await unlink(file) }
    }
    const task = await r.json<{ prompt_id: string }>(`${base}/prompt`, {}, { prompt })
    r.remote.output = flow.output
    return r.accepted(task.prompt_id)
  }
  const history = await r.json<Record<string, History>>(`${base}/history/${r.id}`, {})
  const record = history[r.remote.taskId]
  if (!record) {
    const queue = await r.json<{ queue_pending: unknown[][]; queue_running: unknown[][] }>(`${base}/queue`, {})
    if ([...queue.queue_pending, ...queue.queue_running].some(row => row[1] === r.remote.taskId)) return r.pending()
    throw new ServiceError('ComfyUI 队列与历史中未找到任务，请核对本机服务后重查')
  }
  if (record.status.status_str === 'error') return r.failed('ComfyUI 执行失败，请查看服务控制台')
  if (!record.status.completed) return r.pending()
  const output = record.outputs[r.remote.output]
  const files = output?.videos ?? output?.gifs ?? output?.images
  if (!files?.length) throw new ServiceError('ComfyUI 未返回所选保存节点的文件')
  return r.ready(files.map(({ filename, subfolder, type }) => `${base}/view?${new URLSearchParams({ filename, subfolder, type })}`))
}
