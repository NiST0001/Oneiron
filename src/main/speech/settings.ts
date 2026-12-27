import { readFile } from 'node:fs/promises'
import { isAbsolute, join } from 'node:path'
import { JsonSettingsStore, writeAtomicJson } from '../atomic-json-file'

export const speechFile = (profile: string) => join(profile, 'oneiron-speech.json')
export const defaults = {
  recognition: 'ffmpeg', recognitionModel: '', whisperCli: '', language: 'auto', device: 'cpu', precision: 'default',
  synthesis: 'piper', synthesisModel: '', piper: '', voice: '', speed: '1', recognitionUrl: '', synthesisUrl: ''
}
export type SpeechSettings = typeof defaults

function parse(value: unknown): SpeechSettings {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('语音设置格式错误')
  const result = { ...defaults }
  for (const key of Object.keys(defaults) as (keyof SpeechSettings)[]) {
    const v = (value as Record<string, unknown>)[key]
    if (v === undefined) continue
    if (typeof v !== 'string') throw new Error(`语音设置 ${key} 格式错误`)
    result[key] = v.trim()
  }
  if (!['ffmpeg', 'whisper.cpp', 'faster-whisper', 'funasr', 'openai'].includes(result.recognition)) throw new Error('请选择语音识别引擎')
  if (!['piper', 'openai'].includes(result.synthesis)) throw new Error('请选择语音合成引擎')
  for (const path of [result.whisperCli, result.piper]) if (path && !isAbsolute(path)) throw new Error('请填写程序绝对路径')
  for (const url of [result.recognitionUrl, result.synthesisUrl]) if (url) {
    const base = new URL(url)
    if (!['http:', 'https:'].includes(base.protocol) || base.username || base.password || base.search || base.hash) throw new Error('请填写不含凭据或查询参数的语音服务地址')
  }
  if (!(Number(result.speed) > 0 && Number.isFinite(Number(result.speed)))) throw new Error('语速应为正数')
  return result
}

export async function readSpeech(file: string): Promise<SpeechSettings> {
  try { return parse(JSON.parse(await readFile(file, 'utf8'))) }
  catch (error) { if ((error as NodeJS.ErrnoException).code === 'ENOENT') return { ...defaults }; throw error }
}

export class SpeechStore extends JsonSettingsStore {
  private readonly file: string
  constructor(profile: string) { super('Speech'); this.file = speechFile(profile) }
  read() { return this.enqueue(() => readSpeech(this.file)) }
  save(value: unknown, guard: () => void) {
    return this.enqueue(async () => {
      await readSpeech(this.file)
      const next = parse(value)
      await writeAtomicJson(this.file, next, guard)
      return next
    })
  }
}
