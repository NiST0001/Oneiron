import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { JsonSettingsStore, writeAtomicJson } from '../atomic-json-file'

const file = (profile: string) => join(profile, 'oneiron-multimodal.json')
const defaults = { preferNative: true, autoConvert: true, provider: '', model: '', frames: 6, pdfPages: 10 }
export type MultimodalSettings = typeof defaults

function parse(value: unknown): MultimodalSettings {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('多模态输入设置格式错误')
  const { preferNative, autoConvert, provider, model, frames, pdfPages } = { ...defaults, ...value }
  if (typeof preferNative !== 'boolean' || typeof autoConvert !== 'boolean') throw new Error('多模态输入开关格式错误')
  if (typeof provider !== 'string' || typeof model !== 'string' || !!provider.trim() !== !!model.trim()) {
    throw new Error('请填写提供商和模型 ID，或同时留空。')
  }
  if (!Number.isInteger(frames) || frames < 1 || frames > 32) throw new Error('视频抽帧数应为 1 至 32 的整数')
  if (!Number.isInteger(pdfPages) || pdfPages < 1 || pdfPages > 100) throw new Error('PDF 最大页数应为 1 至 100 的整数')
  return { preferNative, autoConvert, provider: provider.trim(), model: model.trim(), frames, pdfPages }
}

export async function readMultimodal(profile: string): Promise<MultimodalSettings> {
  try { return parse(JSON.parse(await readFile(file(profile), 'utf8'))) }
  catch (error) { if ((error as NodeJS.ErrnoException).code === 'ENOENT') return { ...defaults }; throw error }
}

export class MultimodalStore extends JsonSettingsStore {
  constructor(private readonly profile: string) { super('Multimodal') }
  read() { return this.enqueue(() => readMultimodal(this.profile)) }
  save(value: unknown, guard: () => void) {
    return this.enqueue(async () => {
      await readMultimodal(this.profile)
      const next = parse(value)
      await writeAtomicJson(file(this.profile), next, guard)
      return next
    })
  }
}
