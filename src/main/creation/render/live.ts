import type { OpenProject, Sequence } from '../../../shared/creation'
import { liveAudio } from './audio'
import { previewSpan } from './cache'
import { inputs, localSequence, prepare, renderSource, sequenceFor } from './inputs'
import { monitorSize, picturePlan } from './picture'

export function livePlan(open: OpenProject, sequenceId: string, compositionId?: string, start = 0, maxSide = 960, gpu = false) {
  const root = sequenceFor(open, sequenceId)
  const part = root.compositions?.find(p => p.id === compositionId)
  if (compositionId !== undefined && !part?.angles.length) throw new Error('请选择有机位的嵌套段')
  const views = part?.angles.length ?? 1
  const { width, height } = monitorSize(root, views, maxSide)
  const source = renderSource(open)
  const plan = (sequence: Sequence) => prepare(localSequence(source, sequence), { start }, 'live')
  const master = plan(root)
  const bank = inputs(source)
  const graph: string[] = []
  function picture({ graph: filters, picture, output }: ReturnType<typeof picturePlan>, pin = '') {
    if (width !== root.width || height !== root.height) output.push(`scale=${width}:${height}`, 'setsar=1')
    output.push(`settb=${root.fpsDen}/${root.fps}`, start ? `setpts=N+${start}` : 'setpts=N', 'format=rgba')
    graph.push(...filters, `${picture}${output.join(',')}${pin}`)
  }

  let preview, gpuGraph
  if (part && views > 1) {
    // The saved cut supplies only the mix. All camera pictures share a decoder bank and PTS.
    const pins = part.angles.map((angle, i) => {
      const compositions = root.compositions!.map(p => p === part ? { ...p, cuts: [{ at: 0, angleId: angle.id }] } : p)
      const pin = `[angle${i}]`
      picture(picturePlan(plan({ ...root, compositions }), bank), pin)
      return pin
    })
    graph.push(...bank.clock(), `${pins.join('')}vstack=inputs=${views}`)
  } else {
    const view = picturePlan(master, bank, gpu && !part && !root.compositions?.length)
    if (!part) preview = previewSpan(source, master.sequence, master.cut, view.rows, start, width, height)
    const clock = bank.clock()
    view.graph.push(...clock)
    picture(view)
    gpuGraph = view.gpu?.finish(clock, view.output)
  }
  // Live audio runs in its own pipe, with independent zero-based FFmpeg inputs.
  const audio = liveAudio(source, master)
  const { sources, decoders, seeks } = bank
  return { start, width, height: height * views, ...(part && { viewHeight: height }), ...(preview && { preview }),
    video: { sources, ...(decoders.length && { decoders }), ...(seeks.some(Boolean) && { seeks }), graph: graph.join(';'), ...(gpuGraph && { gpuGraph }) },
    ...(audio && { audio }) }
}
