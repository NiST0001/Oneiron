import type { Clip, OpenProject, Sequence } from '../../../shared/creation'
import { mixAudio } from '../mix'
import { render } from './file'
import { inputs, localSequence, prepare, renderSource, type Inputs, type Plan, type RenderSource } from './inputs'

export function audioPlan({ sequence, out, cut, live }: Plan, sound: Inputs) {
  if (out.animation || (!cut.audio.length && !out.audioOnly)) return []
  const { fps, fpsDen } = sequence
  // Stateful buses need both filter history and lookahead. Slice the finished mix, not its inputs.
  const fullBus = sequence.bus?.normalize || sequence.bus?.limit !== undefined
  const audioStart = live && !fullBus ? Math.max(0, out.start - Math.ceil(fps / fpsDen)) : 0
  const audioEnd = fullBus ? cut.length : out.end
  const from = live ? audioStart : out.start
  const audio = fullBus ? cut.audio : cut.audio.filter(c => c.start < out.end && c.start + c.duration > from)
  const stereo: string[] = []
  // Keep clip envelopes, noise reduction and absolute sample rounding on the original stereo bus.
  const sample = (at: number) => Math.round(at * sequence.sampleRate * fpsDen / fps)
  const origin = sample(audioStart)
  const start = live ? origin : sample(out.start)
  const stamp = origin ? `asettb=1/${sequence.sampleRate},asetpts=N+${origin}` : 'asetpts=N/SR/TB'
  if (audio.length) {
    const tail = audioEnd > out.end ? `:end_sample=${sample(out.end)}` : ''
    stereo.push(mixAudio(sequence, audio, audioEnd, (clip, base) => {
      const { index } = sound.input(clip.assetId, `a:${clip.stream ?? 0}`)
      if (origin) {
        const seek = Math.max(0, base / sequence.sampleRate - 1)
        sound.seeks[index] = Math.min(sound.seeks[index] ?? seek, seek)
      }
      return index
    }, origin), `[sound]atrim=start_sample=${start - origin}${tail},${stamp}[stereo]`)
  } else stereo.push(`anullsrc=r=${sequence.sampleRate}:cl=stereo,atrim=end_sample=${sample(out.end) - start},${stamp}[stereo]`)
  return stereo
}

export function liveAudio(source: RenderSource, plan: Plan) {
  const bank = inputs(source)
  const stereo = audioPlan(plan, bank)
  if (!stereo.length) return
  stereo.push(...bank.clock(), '[stereo]anull')
  const { sources, seeks } = bank
  return { sources, ...(seeks.some(Boolean) && { seeks }), graph: stereo.join(';') }
}

export function liveAudioPlan(open: OpenProject, sequence: Sequence) {
  const source = renderSource(open)
  return liveAudio(source, prepare(localSequence(source, sequence), {}, 'live'))
}

export async function renderSound(open: OpenProject, clips: Clip[], length: number, file: string) {
  const source = renderSource(open)
  const bank = inputs(source)
  // In the absence of a timeline, place audio directly on the 48 kHz sample clock.
  const clock = { fps: 48000, fpsDen: 1, sampleRate: 48000, bus: { limit: 1 } }
  const mix = mixAudio(clock, clips, length, clip => bank.input(clip.assetId, 'a:0').index)
  const args = ['-filter_complex', [mix, ...bank.clock()].join(';'), '-map', '[sound]', '-c:a', 'pcm_s24le']
  await render({ ...bank, cwd: source.cwd, args, total: length }, file, '合成音频')
}
