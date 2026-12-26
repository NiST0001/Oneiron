import { mkdtemp, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { isAbsolute, join } from 'node:path'
import type { Caption, OpenProject, Sequence } from '../../shared/creation'
import { captionFile } from './captions'
import { runMedia } from './programs'
import { liveAudioPlan } from './render'

// Quote the option value, then escape it for the enclosing FFmpeg filtergraph.
function literal(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`.replace(/[\\'[\],;]/g, '\\$&')
}

export async function transcribe(open: OpenProject, sequence: Sequence, args: Record<string, unknown>): Promise<Caption[]> {
  const { model, language = 'auto' } = args
  if (typeof model !== 'string' || !isAbsolute(model)) throw new Error('请指定本机 Whisper 模型文件的绝对路径')
  if (!(await stat(model)).isFile()) throw new Error('请选择 Whisper 模型文件')
  if (typeof language !== 'string' || !language.trim()) throw new Error('请填写 Whisper 语言代码或 auto')
  const audio = liveAudioPlan(open, sequence)
  if (!audio) throw new Error('时间线没有可听音轨')

  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-whisper-'))
  try {
    // The whisper filter emits segment timestamps in SRT; keep its actual boundaries.
    const whisper = `whisper=model=${literal(model)}:language=${literal(language.trim())}:format=srt:destination=speech.srt`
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
