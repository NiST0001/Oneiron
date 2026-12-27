import { mkdtemp, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { isAbsolute, join } from 'node:path'
import type { Caption, OpenProject, Sequence } from '../../shared/creation'
import { readSpeech, speechFile } from '../speech/settings'
import { recognize, synthesize, subtitles } from '../speech/service'
import { captionFile, parseCaptions } from './captions'
import { runMedia } from './programs'
import { liveAudioPlan } from './render'

import { whisperFilter } from '../speech/local'

async function configured(profile: string, args: Record<string, unknown>, kind: 'recognition' | 'synthesis') {
  const config = await readSpeech(speechFile(profile))
  if (config[kind] === 'openai' && args.remote !== true) throw new Error('当前语音接口将收到音频或文字，可能产生费用，请明确选择允许发送')
  return config
}

export async function voiceover<T>(profile: string, args: Record<string, unknown>, guard: () => void, publish: (file: string) => Promise<T>) {
  const config = await configured(profile, args, 'synthesis')
  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-voice-'))
  try {
    const file = join(cwd, 'voice.wav')
    guard()
    await synthesize(config, typeof args.text === 'string' ? args.text : '', file, new AbortController().signal)
    guard()
    return await publish(file)
  } finally { await rm(cwd, { recursive: true, force: true }) }
}

export async function transcribe(open: OpenProject, sequence: Sequence, args: Record<string, unknown>, profile?: string, guard?: () => void): Promise<Caption[]> {
  const { model } = args
  if (profile && (model === undefined || model === '')) {
    const config = await configured(profile, args, 'recognition')
    if (typeof args.language === 'string' && args.language.trim()) config.language = args.language.trim()
    const audio = liveAudioPlan(open, sequence)
    if (!audio) throw new Error('时间线没有可听音轨')
    guard?.()
    const result = await recognize(config, audio, new AbortController().signal, '', guard)
    return parseCaptions(sequence, subtitles(result, false), false)
  }
  if (typeof model !== 'string' || !isAbsolute(model)) throw new Error('请指定本机 Whisper 模型文件的绝对路径')
  if (!(await stat(model)).isFile()) throw new Error('请选择 Whisper 模型文件')
  if (args.language !== undefined && typeof args.language !== 'string') throw new Error('请填写 Whisper 语言代码或 auto')
  const language = args.language?.trim() || (profile && (await readSpeech(speechFile(profile))).language) || 'auto'
  const audio = liveAudioPlan(open, sequence)
  if (!audio) throw new Error('时间线没有可听音轨')

  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-whisper-'))
  try {
    // The whisper filter emits segment timestamps in SRT; keep its actual boundaries.
    const whisper = whisperFilter(model, language)
    const result = await runMedia('ffmpeg', cwd, [
      '-nostdin', '-v', 'error', ...audio.sources.flatMap(file => ['-protocol_whitelist', 'file', '-i', `file:${file}`]),
      '-filter_complex', `${audio.graph},aresample=16000:ochl=mono,${whisper}[speech]`, '-map', '[speech]', '-f', 'null', '-'
    ])
    if (!result || result.spawnNotExecuted) throw new Error('语音识别需要本机 FFmpeg')
    if (result.spawnError || result.exitCode !== 0) throw new Error('语音识别失败，请确认 FFmpeg 支持 whisper 滤镜，并检查本机模型、语言和音轨')
    const draft = { ...sequence }
    await captionFile(draft, 'captions.import', join(cwd, 'speech.srt'))
    return draft.captions!
  } finally {
    await rm(cwd, { recursive: true, force: true })
  }
}
