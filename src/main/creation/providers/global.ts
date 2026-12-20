import { downloadedFiles, localRunner } from './cli'
import { downloadDirectory } from './mapping'
import { landscape, ratios, seconds, ServiceError, spec, type Service } from './services'

const viduVideo = { durations: seconds(2, 8), resolutions: ['1080p'] }
const runwayVideo = { ratios: landscape, durations: seconds(2, 10) }
export const globalModels = [
  spec('vidu', 'text2image:3.1', 'Vidu 3.1 · 文生图', 't2i', { ratios, resolutions: ['1080p', '2k', '4k'] }),
  spec('vidu', 'reference2image:3.1', 'Vidu 3.1 · 参考图', 'i2i', { ratios, resolutions: ['1080p', '2k', '4k'] }),
  spec('vidu', 'text2video:3.1', 'Vidu 3.1 · 文生视频', 't2v', { ...viduVideo, ratios }),
  spec('vidu', 'img2video:3.1', 'Vidu 3.1 · 首帧', 'i2v', viduVideo),
  spec('vidu', 'headtailimg2video:3.1', 'Vidu 3.1 · 首尾帧', 'i2v', viduVideo, 2),
  spec('fal', 'fal-ai/flux/schnell', 'FLUX Schnell', 't2i', { ratios }),
  spec('replicate', 'black-forest-labs/flux-schnell', 'FLUX Schnell', 't2i', { ratios }),
  spec('runway', 'text_to_video:gen4.5', 'Gen-4.5 · 文生视频', 't2v', runwayVideo),
  spec('runway', 'image_to_video:gen4.5', 'Gen-4.5 · 首帧', 'i2v', runwayVideo)
]

export const vidu: Service = async r => {
  r.token('vidu')
  const run = await localRunner('vidu-cli')
  const { model, prompt, resolution, ratio, duration, kind } = r.input
  let args: string[]
  let out: string | undefined
  if (r.submit) {
    const [type, version] = model!.split(':')
    args = ['task', 'submit', '--type', type, '--model-version', version, `--prompt=${prompt}`, '--resolution', resolution ?? '1080p']
    if (kind === 'video') args.push('--duration', String(duration ?? 5))
    if (ratio) args.push('--aspect-ratio', ratio)
    for (const file of r.paths) args.push('--image', file)
    r.dispatch()
  } else {
    args = ['task', 'get', r.remote.taskId]
    if (r.action === 'confirm') {
      out = await downloadDirectory(r.open, 'vidu')
      args.push('--output', out)
    }
    r.guard()
  }
  const { stdout, exitCode } = await run(['--format', 'json', ...args])
  const data = JSON.parse(stdout) as { ok: boolean; task_id: string; state?: string }
  if (!data.ok || exitCode !== 0) throw new ServiceError('Vidu CLI 操作失败，请核对 VIDU_TOKEN 和任务记录')
  if (r.submit) return r.accepted(data.task_id)
  if (String(data.task_id) !== r.remote.taskId) throw new ServiceError('Vidu 回执与任务编号不符')
  if (data.state === 'failed' || data.state === 'canceled') return r.failed()
  return data.state === 'success' ? r.ready([], out ? await downloadedFiles(out) : undefined) : r.pending()
}

export const falSizes: Record<string, string> = { '16:9': 'landscape_16_9', '9:16': 'portrait_16_9', '4:3': 'landscape_4_3', '3:4': 'portrait_4_3', '1:1': 'square_hd' }
export const fal: Service = async r => {
  const base = 'https://queue.fal.run/fal-ai/flux'
  const headers = { Authorization: `Key ${r.token('fal')}` }
  if (r.submit) {

    const task = await r.json<{ request_id: string }>(`${base}/schnell`, headers, { prompt: r.input.prompt, image_size: falSizes[r.input.ratio ?? '1:1'] })
    return r.accepted(task.request_id)
  }
  const url = `${base}/requests/${r.id}`
  const task = await r.json<{ status: string; error?: string }>(`${url}/status`, headers)
  if (task.error || task.status === 'FAILED') return r.failed()
  if (task.status !== 'COMPLETED') return r.pending()
  if (r.action === 'status') return r.ready()
  const result = await r.json<{ images: { url: string }[] }>(url, headers)
  return r.ready(result.images.map(i => i.url))
}

export const replicate: Service = async r => {
  const base = 'https://api.replicate.com/v1'
  const headers = { Authorization: `Bearer ${r.token('replicate')}` }
  if (r.submit) {
    const task = await r.json<{ id: string }>(`${base}/models/black-forest-labs/flux-schnell/predictions`, headers,
      { input: { prompt: r.input.prompt, aspect_ratio: r.input.ratio ?? '1:1', output_format: 'png' } })
    return r.accepted(task.id)
  }
  const task = await r.json<{ status: string; output: string[] | string }>(`${base}/predictions/${r.id}`, headers)
  if (['failed', 'canceled', 'aborted'].includes(task.status)) return r.failed()
  return task.status === 'succeeded' ? r.ready([task.output].flat()) : r.pending()
}

export const runway: Service = async r => {
  const base = 'https://api.dev.runwayml.com/v1'
  const headers = { Authorization: `Bearer ${r.token('runway')}`, 'X-Runway-Version': '2024-11-06' }
  if (r.submit) {
    const [method, model] = r.input.model!.split(':')
    const task = await r.json<{ id: string }>(`${base}/${method}`, headers, { model, promptText: r.input.prompt,
      promptImage: method === 'image_to_video' ? await r.image() : undefined,
      ratio: r.input.ratio === '9:16' ? '720:1280' : '1280:720', duration: r.input.duration ?? 5 })
    return r.accepted(task.id)
  }
  const task = await r.json<{ status: string; output: string[] }>(`${base}/tasks/${r.id}`, headers)
  if (['FAILED', 'CANCELLED', 'CANCELED'].includes(task.status)) return r.failed()
  return task.status === 'SUCCEEDED' ? r.ready(task.output) : r.pending()
}
