import { createWriteStream } from 'node:fs'
import { join } from 'node:path'
import { pipeline } from 'node:stream/promises'
import { command } from './commands'
import { downloadDirectory } from './mapping'
import { ServiceError, type Service } from './services'

// Only a window action on a single local draft reaches this synchronous endpoint.
export const elevenlabs: Service = async r => {
  const cli = r.input.provider === 'elevenlabs-cli'
  const { prompt, voice, mode, duration } = r.input
  const speaker = voice?.trim() || process.env.ELEVENLABS_VOICE_ID?.trim()
  if (mode === 'tts' && !speaker) throw new ServiceError('请填写 ElevenLabs 音色 ID 或设置 ELEVENLABS_VOICE_ID')
  const [path, body] = mode === 'tts'
    ? [`text-to-speech/${encodeURIComponent(speaker!)}`, { text: prompt, model_id: 'eleven_multilingual_v2' }]
    : mode === 'sfx' ? ['sound-generation', { text: prompt, duration_seconds: duration, model_id: 'eleven_text_to_sound_v2' }]
      : ['music', { prompt, music_length_ms: duration == null ? undefined : duration * 1000 }]
  const file = join(await downloadDirectory(r.open, r.input.provider), 'audio.mp3')
  if (cli) {
    const args = mode === 'tts' ? ['text-to-speech', 'convert', '--voice-id', speaker!]
      : mode === 'sfx' ? ['text-to-sound-effects', 'convert'] : ['music', 'compose']
    await command(r, [...args, '--output-format', 'mp3_44100_128', '--output', file, '--json', '-'], true, JSON.stringify(body))
    return r.ready([], [file])
  }
  const key = r.token('elevenlabs')
  r.dispatch()
  const response = await fetch(`https://api.elevenlabs.io/v1/${path}?output_format=mp3_44100_128`, {
    method: 'POST', headers: { 'xi-api-key': key, 'Content-Type': 'application/json', Accept: 'audio/mpeg' }, body: JSON.stringify(body)
  })
  if (!response.ok || !response.body) {
    if (response.status >= 400 && response.status < 500 && response.status !== 408) return r.failed(`ElevenLabs：HTTP ${response.status}`)
    throw new ServiceError('ElevenLabs 未交付音频，请核对账号记录')
  }
  await pipeline(response.body, createWriteStream(file))
  return r.ready([], [file])
}
