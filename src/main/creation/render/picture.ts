import type { Asset, Clip, Sequence } from '../../../shared/creation'
import type { Inputs, Plan } from './inputs'
import { transparentComposite } from '../encode'
import { retimeRange, videoRetime } from '../retime'
import { activeLutId, isHaldLut } from '../assets'
import { captionPlan } from '../captions'
import { animated, compositeFilter, effectFilters, hasAnimatedEffects, transitionFilters, transitionX } from '../effects'
import { fadeClock } from '../fades'
import { gpuComposite } from '../gpu-composite'
import { sourceColorFilters } from '../color'
import { framesToSeconds, secondsToFrames } from '../timeline'

function layerFilters(sequence: Sequence, clip: Clip, asset: Asset, index: number, first: number, frame?: number, lut?: number): string[] {
  const image = asset.kind === 'image'
  const { fps, fpsDen, width, height } = sequence
  const { start, duration, rotation } = clip
  const scale = clip.animation?.scale?.length ? 1 : clip.scale ?? 1
  const local = Math.max(0, (frame ?? first) - start)
  const opacity = animated(clip, 'opacity', frame === undefined ? `round(T*${fps}/${fpsDen})` : local)
  const count = frame === undefined ? duration - local : 1
  // Resample before trimming, including after a keyframe seek, to retain the export clock for VFR.
  const layer = image ? ['trim=end_frame=1'] : videoRetime(sequence, clip, index, frame === undefined ? undefined : local)
  if (!image && frame === undefined && local) layer.push(`trim=start_frame=${local}`)
  layer.push(...sourceColorFilters(asset))
  // Fit the displayed aspect ratio, including sources with non-square pixels.
  const w = width * scale, h = height * scale
  layer.push(`scale='max(1,round(min(${w},${h}*dar)))':'max(1,round(min(${h},${w}/dar)))'`, 'setsar=1', 'format=rgba')
  const hold = image ? [`tpad=stop_mode=clone:stop=${count - 1}`, `settb=${fpsDen}/${fps}`] : []
  const animateStill = image && (hasAnimatedEffects(clip) || !!clip.animation?.rotation?.length)
  if (animateStill) layer.push(...hold)
  layer.push(...effectFilters(clip, index, local, frame !== undefined))
  if (lut !== undefined) {
    // Keep the layer's straight RGBA and rational clock. Only the table repeats, not the picture.
    const timebase = `settb=${fpsDen}/${fps}`
    layer.push(`${timebase}[graded${index}];[${lut}:V:0]trim=end_frame=1,${timebase},setpts=0[lut${index}];`
      + `[graded${index}][lut${index}]haldclut=clut=first`)
  }
  if (clip.animation?.rotation?.length) {
    // rotate fixes its output size on the first frame. Pad both axes symmetrically
    // to the diagonal so later angles fit without moving the centre by half a pixel.
    const degrees = animated(clip, 'rotation', frame === undefined ? `n+${local}` : local)
    const span = (axis: string) => `'${axis}+2*ceil((hypot(iw-2,ih-2)-${axis})/2)'`
    // rotate extends edge pixels for interpolation. Give it a transparent rim.
    layer.push('pad=iw+2:ih+2:1:1:color=black@0', `rotate='(${degrees})*PI/180':ow=${span('iw')}:oh=${span('ih')}:c=black@0`)
  } else if (rotation) {
    const angle = rotation * Math.PI / 180
    layer.push(`rotate=${angle}:ow=round(rotw(${angle})):oh=round(roth(${angle})):c=black@0`)
  }
  if (typeof opacity === 'number' && opacity !== 1) layer.push(`colorchannelmixer=aa=${opacity}`)
  // Scale and filter stills once, then hold the transformed frame on the sequence's rational clock.
  if (!animateStill) layer.push(...hold)
  // Run alpha animation and fades in clip time, including single-frame previews.
  const transition = transitionFilters(clip, index, local, frame !== undefined, sequence)
  if (typeof opacity === 'string' || clip.fadeIn || clip.fadeOut || transition.length) {
    const time = (frames: number) => framesToSeconds(sequence, frames).toFixed(6)
    layer.push(`setpts=N+${local}`)
    if (typeof opacity === 'string') {
      // Evaluate once per frame, not per pixel. Both the option and command parsers unescape commas.
      const target = `colorchannelmixer@opacity${index}`
      const expression = opacity.replaceAll(',', '\\\\,')
      layer.push(`sendcmd='0 [expr] ${target} aa ${expression}'`, `${target}=aa=1`)
    }
    const { shift, ramps } = fadeClock(clip)
    if (shift) layer.push(`setpts=PTS+${shift}`)
    for (const ramp of ramps) layer.push(`fade=t=${ramp.type}:st=${time(ramp.start)}:d=${time(ramp.duration)}:alpha=1`)
    if (shift && transition.length) layer.push(`setpts=N+${local}`)
    layer.push(...transition)
  }
  layer.push(`setpts=N+${frame === undefined ? start + local : 0}`)
  return layer
}

export function monitorSize({ width, height }: Sequence, views = 1, maxSide = 960) {
  // Scale the finished composition so positions, blur radii and subtitles stay in sequence pixels.
  const scale = Math.min(1, maxSide / (Math.max(width, height) * Math.sqrt(views)))
  const even = (size: number) => Math.max(2, 2 * Math.round(size * scale / 2))
  return { width: even(width), height: even(height) }
}

export function picturePlan({ sequence, frame, cut, out, live }: Plan, { input, seeks }: Inputs, useGpu = false) {
  const { width, height, fps, fpsDen } = sequence
  const overlaps = (clip: Clip) => clip.start < out.end && clip.start + clip.duration > out.start
  const video = frame === undefined ? cut.video.filter(overlaps) : cut.video
  // Drawtext counts frames from zero even on a canvas with absolute timestamps.
  const first = out.start
  const { filters: output, rows } = captionPlan(sequence, frame, first, frame === undefined ? out.end : frame + 1)
  const pixel = out.transparent ? 'rgba' : 'rgb24', fill = out.transparent ? 'black@0' : 'black'
  const canvas = `color=${fill}:s=${width}x${height}:r=${fps}/${fpsDen},format=${pixel},trim=end_frame=${out.end - first}`
  const base = `${canvas}${first ? `,setpts=PTS+${first}` : ''}`
  const graph = [`${base}[v0]`]
  const gpu = useGpu ? gpuComposite(sequence, video, first, out.end, base) : undefined
  const composite = out.transparent ? transparentComposite : compositeFilter
  video.forEach((clip, i) => {
    const { index, asset } = input(clip.assetId)
    if (live && first && asset.kind === 'video') {
      // A later clip, speed reversal or another camera may need an earlier frame from the same file.
      const local = Math.max(0, first - clip.start)
      const offset = local ? retimeRange(clip, local, clip.duration - local).offset : clip.offset
      const seek = framesToSeconds(sequence, Math.max(0, Math.floor(offset) - 1))
      seeks[index] = Math.min(seeks[index] ?? seek, seek)
    }
    const lutId = activeLutId(clip)
    const lut = lutId ? input(lutId) : undefined
    if (lut && !isHaldLut(lut.asset)) throw new Error('请选择标准 Hald CLUT 方形 PNG，边长 n³（n 为 2–16 的整数），如 512×512')
    const filters = layerFilters(sequence, clip, asset, i, out.start, frame, lut?.index)
    const clock = frame === undefined ? `(round(t*${fps}/${fpsDen})-${clip.start})` : frame - clip.start
    const move = transitionX(clip, clock)
    const x = `${animated(clip, 'x', clock)}${move ? `+(${move})` : ''}`, y = animated(clip, 'y', clock)
    const source = `[${index}:V:0]${filters.join(',')}`
    graph.push(`${source}[layer${i}]`, composite(clip, i, x, y))
    gpu?.layer(source, i)
  })

  const picture = `[v${video.length}]`
  if (out.transparent) output.unshift('format=rgba')
  if (first && !live) output.push('setpts=PTS-STARTPTS')
  let total = out.end - out.start
  if (out.fps * fpsDen !== fps * out.fpsDen) {
    // Sample from the in-point and quantize the total duration once, including sub-frame excerpts.
    total = Math.max(1, secondsToFrames(out, framesToSeconds(sequence, total)))
    output.push(`fps=${out.fps}/${out.fpsDen}:round=up`, `trim=end_frame=${total}`)
  }
  if (out.width !== width || out.height !== height) {
    const size = `${out.width}:${out.height}`
    // Pad before chroma subsampling so an odd output edge stays on the requested pixel.
    const pad = out.transparent ? ':color=black@0' : ''
    output.push(`scale=${size}:force_original_aspect_ratio=decrease`, `format=${pixel}`, `pad=${size}:(ow-iw)/2:(oh-ih)/2${pad}`, 'setsar=1')
  }
  return { graph, picture, output, rows, gpu, total }
}
