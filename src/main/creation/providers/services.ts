import { readFile } from 'node:fs/promises'
import { dirname, extname, resolve } from 'node:path'
import type { Asset, CreationGuard, GenerationInput, GenerationJob, OpenProject, VisualModelSpec, VisualProvider } from '../../../shared/creation'
import { download } from './evolink'
import { downloadDirectory, reportPercent, type Result } from './mapping'
import { checkOptions } from './options'

export const keys = {
  vidu: 'VIDU_TOKEN', fal: 'FAL_KEY', runway: 'RUNWAYML_API_SECRET', replicate: 'REPLICATE_API_TOKEN',
  minimax: 'MINIMAX_API_KEY', wan: 'DASHSCOPE_API_KEY', pixverse: 'PIXVERSE_API_KEY', elevenlabs: 'ELEVENLABS_API_KEY'
} as const
export const landscape = ['16:9', '9:16']
export const ratios = [...landscape, '1:1', '4:3', '3:4']
export const seconds = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) => i + min)
export function spec(provider: VisualProvider, model: string, name: string, mode: 't2i' | 'i2i' | 't2v' | 'i2v',
  options: Partial<VisualModelSpec> = {}, images = Number(mode.startsWith('i')), max = images): VisualModelSpec {
  return { provider, model, name, mode, ratios: [], generateAudio: false, ...options,
    references: { min: images, max, types: images ? [{ mediaType: 'image', min: images, max }] : [] } }
}
export function validate(input: GenerationInput, assets: Asset[], route?: VisualModelSpec) {
  if (!route || route.provider !== input.provider || route.model !== input.model || !route.mode.endsWith(input.kind === 'image' ? '2i' : '2v')) {
    throw new Error('请重新选择生成服务和模型')
  }
  if (input.seed != null && !route.seedRange) throw new Error('此入口未提供随机种子')
  checkOptions(input, route, assets)
  return route.mode
}
export class ServiceError extends Error {}
export class Request {
  remote: Record<string, string>
  status: Result['status']
  submit: boolean
  input: GenerationInput
  constructor(readonly open: OpenProject, readonly job: GenerationJob, readonly action: 'confirm' | 'status', readonly guard: CreationGuard) {
    this.remote = { ...job.remote }
    this.input = job.input
    this.submit = job.status === 'draft' && action === 'confirm'
    this.status = this.submit ? 'draft' : job.status === 'unknown' ? 'unknown' : 'submitted'
  }
  get id() { return encodeURIComponent(this.remote.taskId) }
  get assets() { return this.input.assetIds.map(id => this.open.project.assets.find(a => a.id === id)!) }
  get paths() { return this.assets.map(a => resolve(dirname(this.open.entry.file), a.path)) }
  async image() {
    const [file] = this.paths
    const format = extname(file).slice(1).toLowerCase().replace(/^jpg$/, 'jpeg')
    return `data:image/${format};base64,${(await readFile(file)).toString('base64')}`
  }
  token(provider: keyof typeof keys) {
    const key = process.env[keys[provider]]?.trim()
    if (!key) throw new ServiceError(`请设置 ${keys[provider]} 后重启 Oneiron`)
    return key
  }
  dispatch() { this.guard(); this.status = 'unknown' }
  async json<T>(url: string, headers: Record<string, string>, body?: object): Promise<T> {
    if (body) this.dispatch()
    else this.guard()
    const response = await fetch(url, body ? { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify(body) } : { headers })
    if (!response.ok) {
      if (body && response.status >= 400 && response.status < 500 && response.status !== 408) this.status = 'failed'
      throw new ServiceError(`${this.input.provider} 请求失败：HTTP ${response.status}`)
    }
    // PixVerse may encode a 64-bit video ID as a JSON number. Preserve the original digits.
    if (this.input.provider === 'pixverse') {
      return JSON.parse(await response.text(), (name: string, value: unknown, context?: { source?: string }) =>
        name === 'video_id' && typeof value === 'number' ? context?.source ?? String(value) : value) as T
    }
    return await response.json() as T
  }
  accepted(id?: string | number): Result {
    if (!id) throw new ServiceError('未收到任务编号，请核对服务记录')
    this.remote.taskId = String(id)
    this.status = 'submitted'
    return this.pending()
  }
  pending(progress?: unknown): Result {
    reportPercent(this.remote, progress)
    return { status: 'submitted', remote: this.remote }
  }
  failed(error = '生成失败或任务已取消'): Result { return { status: 'failed', remote: this.remote, error } }
  async ready(urls: string[] = [], files?: string[]): Promise<Result> {
    this.remote.ready = 'true'
    if (this.action === 'status') return this.pending()
    if (!files && urls.length) {
      files = []
      const dir = await downloadDirectory(this.open, this.input.provider)
      for (const url of new Set(urls)) {
        this.guard()
        files.push(await download(dir, this.job, url, files.length))
      }
    }
    if (!files?.length) throw new ServiceError('未取回原件，请核对原任务')
    return { ...this.pending(), files }
  }
}
export type Service = (request: Request) => Promise<Result>
export async function executeService(service: Service, req: Request): Promise<Result> {
  if (!req.submit && !req.remote.taskId) return { status: 'unknown', error: '缺少原任务编号，请核对服务记录' }
  try { return await service(req) }
  catch (error) {
    return { status: req.status, remote: req.remote, error: error instanceof ServiceError ? error.message : `${req.input.provider} 操作中断，请核对原任务` }
  }
}
