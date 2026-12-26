import type { Sequence } from '../../../shared/creation'
import { frame, number, text, uniqueId, type Args } from './shared'

type Marker = NonNullable<Sequence['markers']>[number]

export function mark(seq: Sequence, args: Args) {
  const markers: Marker[] = seq.markers ??= []
  const used = new Set(markers.map(m => m.id))
  const index = markers.findIndex(m => m.id === args.id)
  if (args.action === 'markers.remove') {
    if (index < 0) throw new Error('未找到标记')
    markers.splice(index, 1)
    return
  }
  function put(at: number, name: string, previous?: Marker) {
    const id = previous?.id ?? (args.action === 'markers.set' && args.id !== undefined ? text(args.id) : uniqueId(used, `marker-${at}`))
    const point: Marker = { ...previous, id, at, name }
    for (const field of ['color', 'note'] as const) {
      if (args[field] === null || args[field] === '') delete point[field]
      else if (args[field] !== undefined) point[field] = text(args[field])
    }
    if (previous) markers[index] = point
    else markers.push(point)
  }
  if (args.action === 'markers.beats') {
    const bpm = number(args.bpm), start = frame(args.start ?? 0), end = frame(args.end)
    if (bpm <= 0 || start >= end) throw new Error('请指定正数 BPM 和有效节拍区间')
    const interval = number(60 / bpm * seq.fps / seq.fpsDen)
    if (interval < 1) throw new Error('相邻节拍间隔小于一帧')
    const prefix = text(args.name ?? '节拍')
    for (let i = 0; ; i++) {
      const at = start + Math.round(i * interval)
      if (at >= end) break
      put(at, `${prefix} ${i + 1}`)
    }
  } else {
    const previous = markers[index]
    put(frame(args.at ?? previous?.at), text(args.name ?? previous?.name ?? '标记'), previous)
  }
  markers.sort((a, b) => a.at - b.at)
}
