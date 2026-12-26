import { dirname } from 'node:path'
import type { Clip, Sequence } from '../../shared/creation'
import { runMedia } from './programs'
import { animated } from './effects'
import { fadeClock } from './fades'
import { audioRetime } from './retime'

const loudness = 'loudnorm=I=-16:TP=-1.5:LRA=11'

// Playback and export share the same stereo bus. Round absolute edit boundaries
// once so adjacent cuts meet on the same sample even at fractional frame rates.
export function mixAudio(sequence: Pick<Sequence, 'sampleRate' | 'fps' | 'fpsDen' | 'bus'>, clips: Clip[], length: number, input: (clip: Clip, sourceSample: number) => number, origin = 0): string {
  const { fps, fpsDen, sampleRate } = sequence
  const sample = (frame: number) => Math.round(frame * sampleRate * fpsDen / fps)
  const graph = clips.map((clip, i) => {
    const { start, stream = 0, pan, bass, treble } = clip
    const startSample = sample(start)
    const localSample = (local: number) => sample(start + local) - startSample
    // Retain the complete filter history for WSOLA, reversal, noise and tone filters.
    const head = Math.max(0, origin - startSample)
    const skip = (clip.speed ?? 1) === 1 && !clip.speedKeys?.length && !clip.denoise && !clip.voiceEnhance && !bass && !treble ? head : 0
    const source = sample(clip.offset) + skip
    // Shift by whole seconds, which are integral on both source and edit sample grids.
    const base = origin ? Math.max(0, Math.floor(source / sampleRate) - 1) * sampleRate : 0
    const volume = animated(clip, 'volume', skip ? `(n+${skip})` : 'n', localSample, skip)
    const filters = audioRetime(sequence, clip, i, skip, base)
    if (clip.denoise) {
      // afftdn delays two 12.5 ms hops. Flush the tail, then realign before applying the envelope.
      const delay = 2 * Math.floor(sampleRate / 80)
      filters.push(`apad=pad_len=${delay}`, 'afftdn=tn=1', `atrim=start_sample=${delay}`, 'asetpts=N/SR/TB')
    }
    // Remove rumble, lift consonants and gently level dialogue before the user's EQ and fader.
    if (clip.voiceEnhance) filters.push('highpass=f=80', 'equalizer=f=3000:t=q:w=1:g=3',
      'acompressor=threshold=0.125:ratio=2:attack=10:release=120:makeup=1.25')
    if (bass) filters.push(`bass=g=${Number(bass)}`)
    if (treble) filters.push(`treble=g=${Number(treble)}`)
    if (pan) filters.push(`stereotools=balance_out=${Number(pan)}`)
    if (typeof volume === 'string') filters.push(`aeval='val(ch)*${volume}':c=same`)
    else if (volume !== 1) filters.push(`volume=${volume}`)
    if (clip.fadeIn || clip.fadeOut) {
      const { shift, ramps } = fadeClock(clip, localSample)
      filters.push(`asettb=1/${sampleRate}`, `asetpts=N+${shift + skip}`)
      for (const ramp of ramps) filters.push(`afade=t=${ramp.type}:ss=${ramp.start}:ns=${ramp.duration}`)
      if (shift || skip) filters.push('asetpts=N')
    }
    if (head > skip) filters.push(`atrim=start_sample=${head}`, 'asetpts=N/SR/TB')
    filters.push(`adelay=${Math.max(0, startSample - origin)}S:all=1`)
    return `[${input(clip, base)}:a:${stream}]${filters.join(',')}[a${i}]`
  })
  const mix = clips.map((_, i) => `[a${i}]`).join('')
  const { volume = 1, limit, normalize } = sequence.bus ?? {}
  const bus = [`amix=inputs=${clips.length}:normalize=0`, `apad=whole_len=${sample(length) - origin}`, `atrim=end_sample=${sample(length) - origin}`]
  // loudnorm works at 192 kHz. Restore the sequence clock before the output fader and sample limiter.
  if (normalize) bus.push(loudness, `aresample=${sampleRate}`)
  if (volume !== 1) bus.push(`volume=${Number(volume)}`)
  // Compensate the lookahead and disable auto makeup so quieter material stays untouched.
  if (limit !== undefined) bus.push(`alimiter=limit=${Number(limit)}:level=0:latency=1`)
  graph.push(`${mix}${bus.join(',')}[sound]`)
  return graph.join(';')
}

// Read the decoded playback mix, including any AAC peak overshoot. Only the input
// metrics describe that file; loudnorm's proposed output is sent to the null muxer.
export async function analyzeBus(file: string) {
  let report = ''
  const result = await runMedia('ffmpeg', dirname(file), [
    '-nostdin', '-hide_banner', '-nostats', '-v', 'info', '-protocol_whitelist', 'file', '-i', `file:${file}`,
    '-map', '0:a:0', '-af', `${loudness}:print_format=json`, '-f', 'null', '-'
  ], chunk => { if (chunk.stream === 'stderr') report += chunk.text })
  if (!result || result.spawnNotExecuted) throw new Error('分析响度需要本机 FFmpeg')
  const stats = report.match(/\{[^{}]*"input_i"[^{}]*\}/)?.[0]
  if (result.spawnError || result.exitCode !== 0 || !stats) throw new Error('混音分析失败，请确认播放文件含有音轨')
  const levels = JSON.parse(stats)
  // Silence or a segment shorter than the integration window may read -inf.
  const reading = (value: string) => Number.isFinite(Number(value)) ? Number(value) : null
  return { integratedLufs: reading(levels.input_i), truePeakDbtp: reading(levels.input_tp), rangeLu: reading(levels.input_lra) }
}
