import type { OpenProject, Sequence } from '../../shared/creation'
import { features } from './audio-analysis/cache'
import { align } from './audio-analysis/correlation'
import { ticks, windows, type Features } from './audio-analysis/features'
import { framesToSeconds, secondsToFrames } from './timeline'

const db = (value: number) => value > 0 ? Number((20 * Math.log10(value)).toFixed(2)) : null

function envelope(data: Features) {
  const values = new Float64Array(data.count)
  let previous = 0
  windows(data, (tick, _peak, rms) => {
    values[tick] = Math.max(0, rms - previous)
    previous = rms
  })
  return values
}

/** Asset frames use the sequence rate from source zero. Timeline frames use the saved playback mix. */
export async function analyzeAudio(open: OpenProject, sequence: Sequence, args: Record<string, unknown>) {
  const { mode, assetId, referenceId } = args
  if (mode === 'sync') {
    if (assetId == null && referenceId == null) throw new Error('同步需要指定至少一份素材，另一端默认使用时间线混音')
    const maxOffsetFrames = args.maxOffsetFrames ?? secondsToFrames(sequence, 30)
    if (typeof maxOffsetFrames !== 'number' || !Number.isSafeInteger(maxOffsetFrames) || maxOffsetFrames < 0) throw new Error('最大偏移须为非负整数帧')
    const target = await features(open, sequence, assetId)
    const reference = await features(open, sequence, referenceId)
    const { lag, score } = align(envelope(target), envelope(reference), Math.round(framesToSeconds(sequence, maxOffsetFrames) * ticks))
    const offsetFrames = score ? secondsToFrames(sequence, lag / ticks) : null
    return { mode, offsetFrames, offsetSeconds: score ? lag / ticks : null, correlation: Number(score.toFixed(4)),
      summary: offsetFrames === null ? '未找到可匹配的声音起点' : `相对参考，目标需移动 ${offsetFrames} 帧（正值向后），相关度 ${score.toFixed(3)}` }
  }
  if (mode !== 'levels' && mode !== 'beats' && mode !== 'silence') throw new Error('请选择 silence、beats、sync 或 levels')
  const frame = (sample: number) => sample * sequence.fps / (sequence.sampleRate * sequence.fpsDen)
  const sampleAt = (tick: number) => Math.round(tick * sequence.sampleRate / ticks)
  const load = async () => {
    const data = await features(open, sequence, assetId)
    const levels = {
      durationFrames: Math.round(frame(data.samples)), peakDb: db(data.peak), rmsDb: db(data.rms),
      peakFrame: data.peak ? Math.floor(frame(data.peakAt)) : null, clippedSamples: data.clippedSamples
    }
    return { data, levels }
  }
  if (mode === 'silence') {
    const thresholdDb = args.thresholdDb ?? -40, minFrames = args.minFrames ?? Math.max(1, secondsToFrames(sequence, 0.3))
    if (typeof thresholdDb !== 'number' || !Number.isFinite(thresholdDb)) throw new Error('静音阈值须为 dBFS 数值')
    if (typeof minFrames !== 'number' || !Number.isSafeInteger(minFrames) || minFrames < 1) throw new Error('最短静音须为正整数帧')
    const { data, levels } = await load()
    const threshold = 10 ** (thresholdDb / 20)
    const intervals: { start: number; end: number }[] = []
    let quiet: number | undefined
    const close = (sample: number) => {
      // Only remove complete quiet frames, including at a partial final window.
      const end = Math.floor(frame(sample))
      if (quiet !== undefined && end - quiet >= minFrames) intervals.push({ start: quiet, end })
      quiet = undefined
    }
    windows(data, (tick, peak) => {
      if (peak <= threshold) quiet ??= Math.ceil(frame(sampleAt(tick)))
      else if (quiet !== undefined) close(sampleAt(tick))
    })
    close(data.samples)
    return { mode, ...levels, thresholdDb, minFrames, intervals, summary: `检测到 ${intervals.length} 段静音（出点帧除外）` }
  }
  const { data, levels } = await load()
  if (mode === 'beats') {
    const beats: number[] = [], gaps: number[] = []
    let baseline = 0, previous = 0, last = -Infinity
    windows(data, (tick, _peak, rms) => {
      const start = sampleAt(tick)
      // A fast rise above the local energy floor marks a candidate beat. Ignore the ringing tail.
      if (rms > Math.max(0.001, baseline * 1.6, previous * 1.25) && start - last >= sequence.sampleRate * 0.2) {
        if (Number.isFinite(last)) gaps.push(start - last)
        beats.push(Math.round(frame(start)))
        last = start
      }
      baseline += (rms - baseline) * 0.05
      previous = rms
    })
    gaps.sort((a, b) => a - b)
    const bpm = gaps.length ? Math.round(60 * sequence.sampleRate / gaps[Math.floor(gaps.length / 2)]) : null
    return { mode, ...levels, beats, bpm, summary: `检测到 ${beats.length} 个候选节拍${bpm ? `，约 ${bpm} BPM` : ''}` }
  }
  return { mode, ...levels, summary: levels.peakDb === null ? '全段静音' : `峰值 ${levels.peakDb} dBFS（第 ${levels.peakFrame} 帧），RMS ${levels.rmsDb} dBFS` }
}
