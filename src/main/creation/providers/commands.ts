import { dirname, join } from 'node:path'
import { downloadedFiles, localRunner } from './cli'
import { downloadDirectory } from './mapping'
import { ServiceError, type Request, type Service } from './services'
import { falSizes } from './global'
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
const videoArgs = (r: Request, model: string) => ['video', 'generate', '--model', model, '--prompt', r.input.prompt,
  ...(r.paths.length ? ['--image', r.paths[0]] : []), '--async', '--output', 'json']

export const mmx: Service = async r => {
  if (r.submit) {
    // Hailuo 2.3 uses service defaults; mmx reserves duration/resolution for H3.
    const task = await receipt<{ taskId: string }>(r, videoArgs(r, 'MiniMax-Hailuo-2.3'), true)
    return r.accepted(task.taskId)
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
  if (r.submit) {
    const { model, duration = 5, resolution = '720P', ratio = '16:9' } = r.input
    const task = await receipt<{ task_id: string }>(r, [...videoArgs(r, model!), '--duration', String(duration),
      '--resolution', resolution, ...(r.paths.length ? [] : ['--ratio', ratio])], true)
    return r.accepted(task.task_id)
  }
  const task = await receipt<{ task_status: string; video_url?: string; results?: { url: string }[] }>(r, videoTask(r.remote.taskId))
  if (['FAILED', 'CANCELED', 'CANCELLED'].includes(task.task_status)) return r.failed()
  if (task.task_status !== 'SUCCEEDED') return r.pending()
  return r.ready(task.video_url ? [task.video_url] : task.results?.map(item => item.url))
}

export const pixverseCli: Service = async r => {
  if (r.submit) {
    const { duration = 5, ratio = '16:9', resolution = '720p', generateAudio } = r.input
    // PixVerse treats a prompt matching a path as a file. Pipe literal text instead.
    const task = await receipt<{ video_id: string }>(r, ['create', 'video', '--model', 'v6', '--prompt', '-',
      '--duration', String(duration), '--quality', resolution, '--aspect-ratio', ratio,
      generateAudio ? '--audio' : '--no-audio', '--no-wait', '--json'], true, r.input.prompt)
    return r.accepted(task.video_id)
  }
  const task = await receipt<{ status_code: number }>(r, ['task', 'status', r.remote.taskId, '--type', 'video', '--json'])
  if ([7, 8, 17].includes(task.status_code)) return r.failed()
  if (task.status_code !== 1) return r.pending()
  if (r.action === 'status') return r.ready()
  const dir = await downloadDirectory(r.open, r.input.provider)
  await command(r, ['asset', 'download', r.remote.taskId, '--type', 'video', '--dest', dir])
  return r.ready([], await downloadedFiles(dir))
}

export const genmedia: Service = async r => {
  const { model, prompt, ratio = '1:1' } = r.input
  if (r.submit) {
    const task = await receipt<{ request_id: string }>(r, ['run', model!, '--prompt', prompt,
      '--image_size', falSizes[ratio], '--async', '--json'], true)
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
    const { model, prompt, ratio = '1:1' } = r.input
    const task = await receipt<{ id: string }>(r, ['run', model!, 'prompt=' + prompt, 'aspect_ratio=' + ratio,
      'output_format=png', '--no-wait', '--no-stream', '--json'], true)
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
