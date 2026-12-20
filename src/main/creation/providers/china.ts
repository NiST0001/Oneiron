import { randomUUID } from 'node:crypto'
import { landscape, ratios, seconds, ServiceError, spec, type Service } from './services'

const hailuo = { durations: [6, 10], resolutions: ['768P', '1080P'], conflicts: [['duration', '10', 'resolution', '1080P']] as [string, string, string, string][] }
const wanVideo = { durations: [5, 10, 15], resolutions: ['720P', '1080P'], generateAudio: true }
export const chinaModels = [
  spec('minimax-cli', 'MiniMax-Hailuo-2.3', '海螺 2.3 · 文生视频', 't2v', { durations: [6] }),
  spec('minimax-cli', 'MiniMax-Hailuo-2.3-i2v', '海螺 2.3 · 首帧', 'i2v', { durations: [6] }),
  spec('wan-cli', 'wan2.6-t2v', '万相 2.6 · 文生视频', 't2v', { ...wanVideo, ratios: landscape, generateAudio: false }),
  spec('wan-cli', 'wan2.6-i2v', '万相 2.6 · 首帧', 'i2v', { ...wanVideo, generateAudio: false }),
  spec('minimax', 'MiniMax-Hailuo-2.3', '海螺 2.3 · 文生视频', 't2v', hailuo),
  spec('minimax', 'MiniMax-Hailuo-2.3-i2v', '海螺 2.3 · 首帧', 'i2v', hailuo),
  spec('wan', 'wan2.6-t2v', '万相 2.6 · 文生视频', 't2v', { ...wanVideo, ratios: landscape }),
  spec('wan', 'wan2.6-i2v', '万相 2.6 · 首帧', 'i2v', wanVideo),
  spec('pixverse', 'v6', 'PixVerse V6 · 文生视频', 't2v', { ratios, durations: seconds(1, 15),
    resolutions: ['360p', '540p', '720p', '1080p'], generateAudio: true })
]

export const minimax: Service = async r => {
  const base = 'https://api.minimax.cn/v1'
  const headers = { Authorization: `Bearer ${r.token('minimax')}` }
  interface Task { base_resp?: { status_code: number }; task_id: string; status: string; file_id: string }
  if (r.submit) {
    const task = await r.json<Task>(`${base}/video_generation`, headers, { model: 'MiniMax-Hailuo-2.3', prompt: r.input.prompt,
      duration: r.input.duration ?? 6, resolution: r.input.resolution ?? '768P', first_frame_image: r.paths.length ? await r.image() : undefined })
    if (task.base_resp?.status_code) return r.failed(`海螺拒绝请求：${task.base_resp.status_code}`)
    return r.accepted(task.task_id)
  }
  const task = await r.json<Task>(`${base}/query/video_generation?task_id=${r.id}`, headers)
  if (task.base_resp?.status_code) throw new ServiceError(`海螺查询失败：${task.base_resp.status_code}`)
  if (task.status === 'Fail') return r.failed()
  if (task.status !== 'Success') return r.pending()
  if (r.action === 'status') return r.ready()
  const result = await r.json<{ file: { download_url: string } }>(`${base}/files/retrieve?file_id=${encodeURIComponent(task.file_id)}`, headers)
  return r.ready([result.file.download_url])
}

export const wan: Service = async r => {
  const base = 'https://dashscope.aliyuncs.com/api/v1'
  const headers = { Authorization: `Bearer ${r.token('wan')}` }
  interface Task { output: { task_id: string; task_status: string; video_url: string } }
  if (r.submit) {
    const { prompt, model, ratio, resolution = '720P', duration = 5, generateAudio } = r.input
    const size = resolution === '1080P' ? ['1920', '1080'] : ['1280', '720']
    const image = r.paths.length ? await r.image() : undefined
    const task = await r.json<Task>(`${base}/services/aigc/video-generation/video-synthesis`, { ...headers, 'X-DashScope-Async': 'enable' }, {
      model, input: { prompt, img_url: image }, parameters: { duration, audio: generateAudio,
        ...(image ? { resolution } : { size: (ratio === '9:16' ? size.reverse() : size).join('*') }) }
    })
    return r.accepted(task.output?.task_id)
  }
  const { output } = await r.json<Task>(`${base}/tasks/${r.id}`, headers)
  if (['FAILED', 'CANCELED', 'UNKNOWN'].includes(output.task_status)) return r.failed()
  return output.task_status === 'SUCCEEDED' ? r.ready([output.video_url]) : r.pending()
}

export const pixverse: Service = async r => {
  const base = 'https://app-api.pixverse.ai/openapi/v2/video'
  const headers = { 'API-KEY': r.token('pixverse'), 'Ai-trace-id': randomUUID() }
  interface Task { ErrCode: number; Resp: { video_id: string | number; status: number; url: string } }
  if (r.submit) {
    const { model, prompt, duration, resolution, ratio, generateAudio } = r.input
    const task = await r.json<Task>(`${base}/text/generate`, headers, { model, prompt, duration: duration ?? 5,
      quality: resolution ?? '720p', aspect_ratio: ratio ?? '16:9', generate_audio_switch: generateAudio })
    if (task.ErrCode) return r.failed(`PixVerse 拒绝请求：${task.ErrCode}`)
    return r.accepted(task.Resp.video_id)
  }
  const task = await r.json<Task>(`${base}/result/${r.id}`, headers)
  if (task.ErrCode) throw new ServiceError(`PixVerse 查询失败：${task.ErrCode}`)
  if (task.Resp.status === 5) return r.pending()
  return task.Resp.status === 1 ? r.ready([task.Resp.url]) : r.failed()
}
