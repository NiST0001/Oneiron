import { existsSync } from 'node:fs'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { extname, isAbsolute, join } from 'node:path'
import { parseCaptions, formatCaptions } from '../creation/captions'
import { findTool } from '../external-tools'
import { localRecognition, localSynthesis, run } from './local'
import type { SpeechSettings } from './settings'

export interface Segment { startMs: number; endMs: number; text: string; speaker?: string }
export interface Transcript { text: string; language?: string; segments: Segment[] }
export interface AudioSource { sources: string[]; graph: string }
const clock = { fps: 1000, fpsDen: 1 }

export function transcript(raw: unknown): Transcript {
  if (typeof raw === 'string') {
    const cues = parseCaptions(clock, raw, raw.trimStart().startsWith('WEBVTT'))
    return { text: cues.map(c => c.text).join('\n'), segments: cues.map(c => ({ startMs: c.start, endMs: c.start + c.duration, text: c.text })) }
  }
  const result = raw as { language?: string; text?: string; segments?: { start: number; end: number; text: string; speaker?: string }[] }
  const segments = (result.segments ?? []).map(({ start, end, text, speaker }) => {
    const startMs = Math.round(start * 1000), endMs = Math.round(end * 1000)
    if (!Number.isFinite(startMs) || !Number.isFinite(endMs) || startMs < 0 || endMs <= startMs || !text.trim()) throw new Error('识别服务返回了无效的分段')
    return { startMs, endMs, text: text.trim(), ...(speaker && { speaker }) }
  })
  const text = result.text?.trim() || segments.map(s => s.text).join('\n')
  if (!text) throw new Error('未识别到语音')
  return { text, segments, language: result.language }
}

export function subtitles(result: Transcript, vtt: boolean) {
  if (!result.segments.length) throw new Error('此模型未返回时间戳，请选择支持分段的识别模型')
  return formatCaptions(clock, result.segments.map(({ startMs, endMs, text, speaker }, i) => ({
    id: String(i), start: startMs, duration: endMs - startMs, text: speaker ? `${speaker}: ${text}` : text
  })), vtt)
}

async function temporary<T>(work: (cwd: string) => Promise<T>) {
  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-speech-'))
  try { return await work(cwd) } finally { await rm(cwd, { recursive: true, force: true }) }
}

async function request(base: string, route: 'transcriptions' | 'speech', body: FormData | string, signal: AbortSignal) {
  if (!base) throw new Error('请在语音设置中填写兼容接口地址')
  const key = route === 'speech' ? process.env.ONEIRON_TTS_API_KEY : process.env.ONEIRON_STT_API_KEY
  const response = await fetch(`${base.replace(/\/+$/, '')}/audio/${route}`, { method: 'POST', signal, body,
    headers: { ...(key && { Authorization: `Bearer ${key}` }), ...(typeof body === 'string' && { 'Content-Type': 'application/json' }) } })
  if (!response.ok) { await response.body?.cancel(); throw new Error(`语音服务请求失败：HTTP ${response.status}`) }
  return response
}

export async function recognize(config: SpeechSettings, source: string | AudioSource, signal: AbortSignal, hotwords = '', check?: () => void) {
  if (!config.recognitionModel) throw new Error('请在设置 → 通用 → 语音服务选择识别模型')
  const audio = typeof source === 'string' ? { sources: [source], graph: '[0:a:0]anull' } : source
  return temporary(async cwd => {
    await run(await findTool('ffmpeg'), ['-nostdin', '-v', 'error', ...audio.sources.flatMap(file => ['-protocol_whitelist', 'file', '-i', `file:${file}`]),
      '-filter_complex', `${audio.graph},aresample=16000:ochl=mono[speech]`, '-map', '[speech]', '-c:a', 'pcm_s16le', 'input.wav'], cwd, signal)
    if (config.recognition !== 'openai') return transcript(await localRecognition(config, cwd, signal, hotwords))
    const form = new FormData()
    form.set('file', new Blob([await readFile(join(cwd, 'input.wav'))], { type: 'audio/wav' }), 'input.wav')
    form.set('model', config.recognitionModel)
    const diarize = config.recognitionModel.endsWith('-diarize')
    form.set('response_format', diarize ? 'diarized_json' : config.recognitionModel.startsWith('gpt-4o') ? 'json' : 'verbose_json')
    if (diarize) form.set('chunking_strategy', 'auto')
    if (config.language && config.language !== 'auto') form.set('language', config.language)
    if (hotwords && !diarize) form.set('prompt', hotwords)
    check?.()
    const response = await request(config.recognitionUrl, 'transcriptions', form, signal)
    return transcript(await response.json())
  })
}

export async function synthesize(config: SpeechSettings, text: string, file: string, signal: AbortSignal) {
  if (!text.trim() || !config.synthesisModel) throw new Error('请填写朗读文本并配置合成模型')
  if (!isAbsolute(file) || extname(file).toLowerCase() !== '.wav') throw new Error('请指定新 WAV 文件的绝对路径')
  if (existsSync(file)) throw Object.assign(new Error('语音输出文件已存在，请另选路径'), { code: 'EEXIST' })
  const bytes = config.synthesis === 'openai' ? Buffer.from(await (await request(config.synthesisUrl, 'speech', JSON.stringify({
    model: config.synthesisModel, input: text, voice: config.voice || 'alloy', speed: Number(config.speed), response_format: 'wav'
  }), signal)).arrayBuffer()) : await temporary(cwd => localSynthesis(config, text, cwd, signal))
  if (bytes.toString('ascii', 0, 4) !== 'RIFF' || bytes.toString('ascii', 8, 12) !== 'WAVE') throw new Error('语音服务未返回 WAV 音频')
  signal.throwIfAborted()
  await writeFile(file, bytes, { flag: 'wx' })
  return { file, bytes: bytes.length }
}
