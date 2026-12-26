import type { Sequence } from '../../../shared/creation'

export type Args = Record<string, unknown>

export function frame(n: unknown): number {
  if (typeof n !== 'number' || !Number.isSafeInteger(n) || n < 0) throw new Error('请指定非负整数帧')
  return n
}

export function number(n: unknown): number {
  if (typeof n !== 'number' || !Number.isFinite(n)) throw new Error('请指定有效数值')
  return n
}

export function text(value: unknown): string {
  if (typeof value !== 'string' || !value.trim()) throw new Error('请指定名称或 ID')
  return value
}

export function uniqueId(used: Set<string>, base: string) {
  let id = base
  for (let i = 2; used.has(id); i++) id = `${base}-${i}`
  used.add(id)
  return id
}

export function findClip(seq: Sequence, id: unknown) {
  for (const track of seq.tracks) {
    const clip = track.clips.find(c => c.id === id)
    if (clip) return { track, clip }
  }
  throw new Error(`未找到素材片段：${id}`)
}

// Property edits address exact streams. Unlike cuts they never expand links or groups.
export function targets(seq: Sequence, args: Args) {
  const ids = args.clipIds ?? [args.clipId]
  if (!Array.isArray(ids) || !ids.length) throw new Error('请指定素材片段')
  if (ids.length === 1) return [findClip(seq, ids[0])]
  const wanted = new Set(ids)
  const found = new Map<string, ReturnType<typeof findClip>>()
  for (const track of seq.tracks) for (const clip of track.clips) {
    if (wanted.has(clip.id)) found.set(clip.id, { track, clip })
  }
  return [...wanted].map(id => {
    const target = found.get(id)
    if (!target) throw new Error(`未找到素材片段：${id}`)
    return target
  })
}
