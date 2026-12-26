import type { Clip, Sequence } from '../../shared/creation'

// overlay_vulkan has integer origins and repeats its final secondary frame.
// Only build one GPU stack for a common overlap; sequential cuts stay on CPU.
export function gpuComposite({ width, height, fps, fpsDen }: Sequence, clips: Clip[], first: number, end: number, canvas: string) {
  if (clips.length < 2) return
  let begin = first, stop = end
  for (const clip of clips) {
    const { x = 0, y = 0, scale = 1, blend = 'normal' } = clip
    if (blend !== 'normal' || clip.animation || clip.rotation || clip.transition || clip.grade || clip.mask || clip.key ||
      clip.speedKeys?.length || (clip.speed ?? 1) !== 1 || scale <= 0 || scale > 1 ||
      !Number.isInteger(x) || !Number.isInteger(y) || Math.abs(x) >= width || Math.abs(y) >= height) return
    begin = Math.max(begin, clip.start)
    stop = Math.min(stop, clip.start + clip.duration)
  }
  if (begin >= stop) return

  const graph = [`${canvas},format=rgba,hwupload[v0]`]
  function layer(source: string, i: number) {
    const { start, x = 0, y = 0 } = clips[i]
    // Fit uses the actual decoded DAR. Centre in packed RGBA after effects,
    // matching overlay's truncation towards zero even for a clipped odd edge.
    const left = Math.max(0, -x), top = Math.max(0, -y)
    const filters = ['format=rgba',
      `pad=${width + left}:${height + top}:trunc((${width}-iw)/2-${left})+${left}:trunc((${height}-ih)/2-${top})+${top}:color=black@0`]
    if (left || top) filters.push(`crop=${width}:${height}:${left}:${top}`)
    // Transparent preroll and one transparent EOF frame implement eof_action=pass.
    // Keep the CPU filter chain (including gblur) before the only layer upload.
    filters.push(`tpad=start=${Math.max(0, start - first)}:stop=1:color=black@0`, `trim=end_frame=${end - first}`,
      `settb=${fpsDen}/${fps}`, `setpts=N+${first}`, 'hwupload')
    graph.push(`${source},${filters.join(',')}[layer${i}]`,
      `[v${i}][layer${i}]overlay_vulkan=x=${Math.max(0, x)}:y=${Math.max(0, y)}[v${i + 1}]`)
  }
  function finish(clock: string[], output: string[]) {
    return [...graph, ...clock, `[v${clips.length}]hwdownload,format=rgba,format=rgb24,${output.join(',')}`].join(';')
  }
  return { layer, finish }
}
