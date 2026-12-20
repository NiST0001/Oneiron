import { dirname, join } from 'node:path'
import { downloadedFiles, localRunner } from './cli'
import { downloadDirectory } from './mapping'
import { ServiceError, type Request, type Service } from './services'
import { falSizes } from './global'
import { pixModels } from './cli-models'
import { validate } from './services'
import { evoRequest } from './evolink/request'

export const binaries = {
  'minimax-cli': 'mmx', 'wan-cli': 'bl', 'pixverse-cli': 'pixverse', 'fal-cli': 'genmedia',
  'replicate-cli': 'replicate', 'evolink-cli': 'evolink', 'comfyui-cli': 'comfy', 'elevenlabs-cli': 'elevenlabs'
} as const

// Only the billable invocation retires the draft. Uploads and reads keep their original state.
export async function command(r: Request, args: string[], submit = false, stdin?: string) {
  const binary = binaries[r.input.provider as keyof typeof binaries]
  const run = await localRunner(binary)
  if (submit) r.dispatch()
  else r.guard()
  const { exitCode, stdout } = await run(args, stdin)
  if (exitCode !== 0) throw new ServiceError(`${binary} 调用失败，请核对 CLI 登录状态与任务记录`)
  return stdout
}

export async function receipt<T>(r: Request, args: string[], submit = false, stdin?: string): Promise<T> {
  const stdout = await command(r, args, submit, stdin)
  return JSON.parse(stdout, (key: string, value: unknown, context?: { source?: string }) =>
    typeof value === 'number' && /(_id|Id)$/.test(key) ? context?.source ?? String(value) : value)
}

const videoTask = (id: string) => ['video', 'task', 'get', '--task-id', id, '--output', 'json']
function videoArgs(r: Request, model: string) {
  const args = ['video', 'generate', '--model', model, '--prompt', r.input.prompt, '--async', '--output', 'json']
  const [first, last] = r.paths
  if (r.input.model === 'MiniMax-H3-reference') {
    const assets = r.assets
    r.paths.forEach((file, i) => args.push('--reference-' + assets[i].kind, file))
    return args
  }
  if (first) args.push('--image', first)
  if (last) args.push('--last-frame', last)
  return args
}

function inputs(r: Request): Record<string, string> {
  const { options, seed } = r.input
  return seed == null ? { ...options } : { ...options, seed: String(seed) }
}

function flags(options: Record<string, string>) {
  return Object.entries(options).flatMap(([key, value]) => key === 'negative_prompt'
    ? ['--negative-prompt=' + value] : ['--' + key.replaceAll('_', '-'), value])
}

// mmx and bl both save synchronous image results into the supplied empty directory.
async function imageFiles(r: Request, args: string[]) {
  if (!r.submit) throw new ServiceError('请核对已提交的图片任务')
  const dir = await downloadDirectory(r.open, r.input.provider)
  await command(r, [...args, '--out-dir', dir, '--output', 'json'], true)
  return r.ready([], await downloadedFiles(dir))
}

export const mmx: Service = async r => {
  const { kind, model, prompt, duration, resolution, ratio } = r.input
  if (kind === 'image') {
    const args = ['image', 'generate', '--model', model!.replace(/-i2i$/, ''), '--prompt', prompt]
    const params = inputs(r)
    if (params.prompt_optimizer) { args.push('--prompt-optimizer'); delete params.prompt_optimizer }
    if (params.prompt_enhance === 'false') { args.push('--no-prompt-enhance'); delete params.prompt_enhance }
    if (r.input.size) {
      const [width, height] = r.input.size.split('x')
      if (model === 'image-01') args.push('--width', width, '--height', height)
      else args.push('--size', r.input.size)
    }
    if (ratio) args.push('--aspect-ratio', ratio)
    if (resolution) args.push('--area', resolution)
    for (const path of r.paths) args.push('--image', path)
    return imageFiles(r, [...args, ...flags(params)])
  }
  const h3 = model!.startsWith('MiniMax-H3')
  if (r.submit) {
    const args = videoArgs(r, h3 ? 'MiniMax-H3' : model!.replace(/-i2v$/, ''))
    if (h3) {
      if (ratio) args.push('--ratio', ratio)
      if (resolution) args.push('--resolution', resolution)
      if (duration) args.push('--duration', String(duration))
    }
    const task = await receipt<{ taskId: string }>(r, args, true)
    return r.accepted(task.taskId)
  }
  if (h3) {
    const task = await receipt<{ status: string; url: string }>(r, [...videoTask(r.remote.taskId), '--model', 'MiniMax-H3'])
    if (['failed', 'cancelled', 'expired'].includes(task.status)) return r.failed()
    return task.status === 'succeeded' ? r.ready([task.url]) : r.pending()
  }
  const task = await receipt<{ status: string; file_id: string }>(r, videoTask(r.remote.taskId))
  if (task.status === 'Fail' || task.status === 'Failed') return r.failed()
  if (task.status !== 'Success') return r.pending()
  if (r.action === 'status') return r.ready()
  const file = join(await downloadDirectory(r.open, r.input.provider), 'video.mp4')
  await command(r, ['video', 'download', '--file-id', task.file_id, '--out', file])
  return r.ready([], [file])
}

export const bailian: Service = async r => {
  if (r.input.kind === 'image') {
    const { prompt, model, ratio } = r.input
    const args = ['image', r.paths.length ? 'edit' : 'generate', '--model', model!, '--prompt', prompt, ...flags(inputs(r))]
    if (ratio) args.push('--size', ratio)
    for (const path of r.paths) args.push('--image', path)
    return imageFiles(r, args)
  }
  if (r.submit) {
    const { model, duration = 5, resolution = '720P', ratio = '16:9' } = r.input
    const task = await receipt<{ task_id: string }>(r, [...videoArgs(r, model!.startsWith('wan3.') ? 'wan3.0-video' : model!),
      ...flags(inputs(r)), '--duration', String(duration),
      '--resolution', resolution, ...(r.paths.length ? [] : ['--ratio', ratio])], true)
    return r.accepted(task.task_id)
  }
  const task = await receipt<{ task_status: string; video_url?: string; results?: { url: string }[] }>(r, videoTask(r.remote.taskId))
  if (['FAILED', 'CANCELED', 'CANCELLED'].includes(task.task_status)) return r.failed()
  if (task.task_status !== 'SUCCEEDED') return r.pending()
  return r.ready(task.video_url ? [task.video_url] : task.results?.map(item => item.url))
}

export const pixverseCli: Service = async r => {
  const { kind, duration, ratio, resolution, generateAudio, model, prompt } = r.input
  if (r.submit) {
    const route = (await pixModels(kind, r.guard)).find(s => s.model === model)
    validate(r.input, r.assets, route)
    const args = ['create', kind, '--model', model!.split(':')[0], '--prompt', '-', '--no-wait', '--json']
    if (model!.endsWith(':gif')) args.push('--output-format', 'gif')
    if (kind === 'video') args.push('--duration', String(duration ?? route?.durations?.find(v => v === 5) ?? route?.durations?.[0] ?? 5))
    if (resolution) args.push('--quality', resolution)
    if (ratio) args.push('--aspect-ratio', ratio)
    if (generateAudio != null) args.push(generateAudio ? '--audio' : '--no-audio')
    if (r.paths.length) args.push(r.paths.length > 1 ? '--images' : '--image', ...r.paths)
    for (const [key, value] of Object.entries(inputs(r))) {
      const name = key.replaceAll('_', '-')
      if (value === 'true' || value === 'false') args.push((value === 'true' ? '--' : '--no-') + name)
      else args.push('--' + name, value)
    }
    // Use stdin so a prompt matching a local file name stays literal.
    const task = await receipt<{ video_id: string; image_id: string }>(r, args, true, prompt)
    return r.accepted(kind === 'video' ? task.video_id : task.image_id)
  }
  const task = await receipt<{ status_code: number }>(r, ['task', 'status', r.remote.taskId, '--type', kind, '--json'])
  if ([7, 8, 17].includes(task.status_code)) return r.failed()
  if (task.status_code !== 1) return r.pending()
  if (r.action === 'status') return r.ready()
  const dir = await downloadDirectory(r.open, r.input.provider)
  await command(r, ['asset', 'download', r.remote.taskId, '--type', kind, '--dest', dir])
  return r.ready([], await downloadedFiles(dir))
}

export const genmedia: Service = async r => {
  const { model, prompt, ratio } = r.input
  if (r.submit) {
    const task = await receipt<{ request_id: string }>(r, ['run', model!, '--prompt', prompt,
      ...(ratio ? ['--image_size', falSizes[ratio]] : []), ...Object.entries(inputs(r)).flatMap(([key, value]) => ['--' + key, value]), '--async', '--json'], true)
    return r.accepted(task.request_id)
  }
  const args = ['status', model!, r.remote.taskId, '--json']
  if (r.action === 'status') {
    const task = await receipt<{ status: string }>(r, args)
    if (['FAILED', 'CANCELLED', 'CANCELED'].includes(task.status)) return r.failed()
    return task.status === 'COMPLETED' ? r.ready() : r.pending()
  }
  const task = await receipt<{ result: { images: { url: string }[] } }>(r, [...args, '--result'])
  return r.ready(task.result.images.map(i => i.url))
}

export const replicateCli: Service = async r => {
  if (r.submit) {
    const { model, prompt, ratio } = r.input
    const task = await receipt<{ id: string }>(r, ['run', model!, 'prompt=' + prompt, ...(ratio ? ['aspect_ratio=' + ratio] : []),
      ...Object.entries(inputs(r)).map(([key, value]) => key + '=' + value),
      '--no-wait', '--no-stream', '--json'], true)
    return r.accepted(task.id)
  }
  const task = await receipt<{ status: string; output: string[] | string }>(r, ['prediction', 'show', r.remote.taskId, '--json'])
  if (['failed', 'canceled', 'aborted'].includes(task.status)) return r.failed()
  return task.status === 'succeeded' ? r.ready([task.output].flat()) : r.pending()
}

export const evoCli: Service = async r => {
  if (r.submit) {
    const request = evoRequest(r.input, r.open.project.assets, dirname(r.open.entry.file))
    const media: Record<string, string[]> = {}
    for (const { name, file } of request.references) {
      const upload = await receipt<{ file_url: string }>(r, ['upload', file, '--json'])
      if (!upload.file_url) throw new ServiceError('EvoLink CLI 未返回参考素材地址')
      ;(media[name] ??= []).push(upload.file_url)
    }
    const input = request.body(media)
    delete input.model
    const task = await receipt<{ task_id: string }>(r, ['generate', r.input.kind, '--model', r.input.model!,
      '--input', JSON.stringify(input), '--skip-estimate', '--json'], true)
    return r.accepted(task.task_id)
  }
  const task = await receipt<{ status: string; progress?: number; results?: { url: string }[] }>(r,
    ['tasks', 'get', r.remote.taskId, '--json'])
  if (['failed', 'cancelled', 'canceled'].includes(task.status)) return r.failed()
  if (task.status !== 'completed') return r.pending(task.progress)
  const urls = task.results?.map(result => result.url)
  if (urls && urls.length > 1) r.remote.count = String(urls.length)
  return r.ready(urls)
}
