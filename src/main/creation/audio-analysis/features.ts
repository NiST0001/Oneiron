import { runMedia } from '../programs'

export const ticks = 100 // 10 ms windows, independent of the edit clock
const blockSize = 4096
export type Recipe = { sources: string[]; graph: string; seeks?: number[] }
export type Features = Awaited<ReturnType<typeof decode>>

// Store interleaved peak and RMS, 8 bytes/window. Only the final block needs trimming.
export async function decode(cwd: string, { sources, graph, seeks }: Recipe, rate: number) {
  const blocks: Float32Array[] = []
  let block = new Float32Array(blockSize * 2)
  let samples = 0, power = 0, peak = 0, peakAt = 0, clippedSamples = 0
  let count = 0, start = 0, next = Math.round(rate / ticks), sum = 0, high = 0
  function flush() {
    const index = (count % blockSize) * 2
    if (!index) {
      if (count) block = new Float32Array(blockSize * 2)
      blocks.push(block)
    }
    block[index] = high
    block[index + 1] = Math.sqrt(sum / (samples - start))
    power += sum
    sum = high = 0
    start = samples
    count++
    next = Math.round((count + 1) * rate / ticks)
  }
  // A partial stereo pair may cross any stdout chunk boundary.
  let tail = Buffer.alloc(0)
  const result = await runMedia('ffmpeg', cwd, [
    '-nostdin', '-v', 'error', ...sources.flatMap((file, i) => [
      '-protocol_whitelist', 'file', ...(seeks?.[i] ? ['-ss', String(seeks[i])] : []), '-i', `file:${file}`
    ]),
    '-filter_complex', `${graph},aresample=${rate}:clev=1:ochl=stereo:osf=flt[pcm]`, '-map', '[pcm]', '-f', 'f32le', 'pipe:1'
  ], undefined, bytes => {
    const chunk = tail.length ? Buffer.concat([tail, bytes]) : bytes
    let i = 0
    for (; i + 8 <= chunk.length; i += 8) {
      const l = chunk.readFloatLE(i), r = chunk.readFloatLE(i + 4)
      const value = Math.max(Math.abs(l), Math.abs(r))
      if (value > peak) { peak = value; peakAt = samples }
      if (value >= 1) clippedSamples++
      high = Math.max(high, value)
      sum += (l * l + r * r) / 2
      if (++samples === next) flush()
    }
    if (tail.length || i < chunk.length) tail = Buffer.from(chunk.subarray(i))
  })
  if (!result || result.spawnNotExecuted) throw new Error('音频分析需要本机 FFmpeg')
  if (result.spawnError || result.exitCode !== 0 || tail.length || !samples) throw new Error('音频分析失败，请确认素材含有可解码的音轨')
  if (samples > start) flush()
  if (count % blockSize) blocks[blocks.length - 1] = block.slice(0, (count % blockSize) * 2)
  return { blocks, count, samples, peak, peakAt, clippedSamples, rms: Math.sqrt(power / samples) }
}

export function windows(features: Features, visit: (tick: number, peak: number, rms: number) => void) {
  let tick = 0
  for (const block of features.blocks) {
    for (let i = 0; i < block.length; i += 2) visit(tick++, block[i], block[i + 1])
  }
}
