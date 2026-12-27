import { randomUUID } from 'node:crypto'
import { mkdir } from 'node:fs/promises'
import { isAbsolute, join } from 'node:path'
import { readSpeech, speechFile } from './settings'
import { recognize, synthesize } from './service'

/** Explicitly confirmed desktop commands. No session prompt, no microphone access. */
export async function speechCommand(profile: string, name: 'stt' | 'tts', argument: string, check: () => void) {
  if (name === 'stt' && !isAbsolute(argument)) throw new Error('用法：/stt 音视频文件绝对路径')
  if (name === 'tts' && !argument.trim()) throw new Error('用法：/tts 要朗读的文字')
  const config = await readSpeech(speechFile(profile))
  const { signal } = new AbortController()
  check()
  if (name === 'stt') {
    return (await recognize(config, argument, signal, '', check)).text
  }
  const folder = join(profile, 'speech')
  await mkdir(folder, { recursive: true })
  check()
  const file = join(folder, `${randomUUID()}.wav`)
  await synthesize(config, argument, file, signal)
  return `语音已保存：${file}`
}
