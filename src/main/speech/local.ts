import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { isAbsolute, join } from 'node:path'
import { CommandRunner } from '../command-runner'
import { findTool } from '../external-tools'
import type { SpeechSettings } from './settings'

// Quote the option value, then escape it for the enclosing FFmpeg filtergraph.
function literal(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`.replace(/[\\'[\],;]/g, '\\$&')
}
export function whisperFilter(model: string, language: string) {
  return `whisper=model=${literal(model)}:language=${literal(language)}:format=srt:destination=speech.srt`
}

export async function run(executable: string | undefined, args: string[], cwd: string, signal: AbortSignal, input?: string) {
  if (!executable) throw new Error('请先配置语音引擎的本机程序')
  signal.throwIfAborted()
  const runner = new CommandRunner(), id = randomUUID()
  const cancel = () => { void runner.cancel(id) }
  signal.addEventListener('abort', cancel, { once: true })
  try {
    const result = await runner.run(id, { executable, args, cwd, input }, () => {})
    signal.throwIfAborted()
    if (result.spawnError || result.exitCode !== 0) throw new Error(`语音处理失败：${executable}，请检查模型、引擎依赖与输入格式`)
  } finally { signal.removeEventListener('abort', cancel) }
}

// Only local model directories are accepted. Pass all user data through stdin.
const python = `import json,sys,os
os.environ['HF_HUB_OFFLINE']='1'
c=json.load(sys.stdin)
model=c['recognitionModel']
lang=c['language']
if c['recognition']=='faster-whisper':
 from faster_whisper import WhisperModel
 engine=WhisperModel(model,device=c['device'],compute_type=c['precision'],local_files_only=True)
 segments,info=engine.transcribe('input.wav',language=None if lang=='auto' else lang,hotwords=c['hotwords'] or None)
 result={'language':info.language,'segments':[{'start':s.start,'end':s.end,'text':s.text} for s in segments]}
else:
 from funasr import AutoModel
 engine=AutoModel(model=model,device=c['device'],disable_update=True)
 out=engine.generate(input='input.wav',language=lang,hotword=c['hotwords'],sentence_timestamp=True)[0]
 result={'text':out.get('text',''),'segments':[{'start':s['start']/1000,'end':s['end']/1000,'text':s['text'],'speaker':str(s['spk']) if 'spk' in s else None} for s in out.get('sentence_info',[])]}
with open('speech.json','w',encoding='utf8') as f: json.dump(result,f,ensure_ascii=False)`

export async function localRecognition(config: SpeechSettings, cwd: string, signal: AbortSignal, hotwords: string) {
  const { recognition, recognitionModel: model, language } = config
  if (!isAbsolute(model)) throw new Error('请填写本机识别模型绝对路径')
  if (recognition === 'whisper.cpp') {
    await run(config.whisperCli, ['-m', model, '-f', 'input.wav', '-l', language, '-osrt', '-of', 'speech',
      ...(config.device === 'cpu' ? ['-ng'] : []), ...(hotwords ? ['--prompt', hotwords] : [])], cwd, signal)
  } else if (recognition === 'ffmpeg') {
    await run(await findTool('ffmpeg'), ['-nostdin', '-v', 'error', '-i', 'input.wav', '-af', whisperFilter(model, language), '-f', 'null', '-'], cwd, signal)
  } else {
    await run(await findTool('python'), ['-c', python], cwd, signal, JSON.stringify({ ...config, hotwords }))
    return JSON.parse(await readFile(join(cwd, 'speech.json'), 'utf8')) as unknown
  }
  return readFile(join(cwd, 'speech.srt'), 'utf8')
}

export async function localSynthesis(config: SpeechSettings, text: string, cwd: string, signal: AbortSignal) {
  if (!isAbsolute(config.synthesisModel)) throw new Error('请填写 Piper 模型绝对路径')
  await run(config.piper, ['--model', config.synthesisModel, '--output_file', 'speech.wav', '--length_scale', String(1 / Number(config.speed)),
    ...(config.voice ? ['--speaker', config.voice] : [])], cwd, signal, text + '\n')
  return readFile(join(cwd, 'speech.wav'))
}
