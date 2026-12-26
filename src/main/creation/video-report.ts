import { readdir, stat } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import type { CreationProject, Director, OpenProject, Sequence } from '../../shared/creation'
import { activeLutId, isHaldLut } from './assets/common'
import { compose, trackClips } from './compositions'
import { exportSettings } from './encode'
import { assetMentions } from './entities'
import { laneKind, lanes, localFrames } from './lanes'
import { trackMarks } from './timeline'

type Span = { start: number; end: number }
type Location = { sequenceId: string; sequenceName: string; trackId?: string; clipId?: string; start?: number; end?: number; role: string }

// Direct references keep editable IDs, including alternate takes and hidden tracks.
function usage(project: CreationProject, args: Record<string, unknown>) {
  const index = new Map<string, Location[]>(project.assets.map(a => [a.id, []]))
  for (const sequence of project.sequences) {
    const video = { sequenceId: sequence.id, sequenceName: sequence.name }
    function add(id: string | undefined, location: Omit<Location, 'sequenceId' | 'sequenceName'>) {
      if (!id) return
      const positions = index.get(id) ?? []
      positions.push({ ...video, ...location })
      index.set(id, positions)
    }
    add(sequence.coverId, { role: 'cover' })
    for (const lane of lanes(sequence).tracks) {
      const trackId = lane.id
      for (const clip of lane.clips) {
        const pos = { trackId, clipId: clip.id, start: clip.start, end: clip.start + clip.duration }
        add(clip.assetId, { ...pos, role: 'clip' })
        add(clip.grade?.lutId, { ...pos, role: 'lut' })
      }
      for (const g of lane.generations ?? []) {
        const pos = { trackId, clipId: g.id, start: g.start, end: g.start + g.duration }
        for (const id of new Set([g.selectedId, ...g.versions ?? []])) {
          add(id, { ...pos, role: id === g.selectedId ? 'selected' : 'version' })
        }
        function references(direction: Pick<Director, 'assetIds' | 'prompt' | 'fields'>, at = 0) {
          const ids = new Set(direction.assetIds)
          for (const text of [direction.prompt, ...Object.values(direction.fields ?? {})]) {
            assetMentions(project, text, asset => { ids.add(asset.id); return '' }, 'keep')
          }
          for (const id of ids) add(id, { ...pos, start: g.start + at, role: 'reference' })
        }
        if (g.director) references(g.director)
        for (const id of g.director?.animaticAssetIds ?? []) add(id, { ...pos, role: 'animatic' })
        const { shots, frames, cues } = trackMarks(g)
        for (const shot of shots) references(shot, shot.start)
        for (const frame of frames) {
          add(frame.assetId, { ...pos, start: g.start + frame.at, role: 'keyframe' })
          references(frame, frame.at)
        }
        for (const cue of cues) references({ prompt: cue.text, fields: cue.fields }, cue.at)
      }
    }
  }
  const names = new Map([...project.deletedAssets ?? [], ...project.assets].map(a => [a.id, a.name]))
  const assets = [...index].filter(([id]) => args.assetId === undefined || id === args.assetId)
    .map(([assetId, locations]) => ({ assetId, name: names.get(assetId) ?? assetId, locations }))
  const used = assets.filter(a => a.locations.length)
  const summary = [`视频引用 ${used.length} 项，未引用 ${assets.length - used.length} 项`, ...used.map(a =>
    `${a.name}：${a.locations.map(l => l.sequenceName + (l.start === undefined ? '（封面）' : ` @ ${l.start} 帧`)).join('、')}`)].join('\n')
  return { summary, assets }
}

// Measure only the project's Cache tree. Files directly under Cache include stills and temporary renders.
async function cacheReport(root: string) {
  const groups = new Map<string, { folder: string; files: number; bytes: number }>()
  async function visit(path: string, folder?: string) {
    const entries = await readdir(path, { withFileTypes: true }).catch(error => {
      if (error.code === 'ENOENT') return []
      throw error
    })
    for (const entry of entries) {
      const file = join(path, entry.name)
      if (entry.isDirectory()) await visit(file, folder ?? entry.name)
      if (!entry.isFile()) continue
      const info = await stat(file).catch(error => {
        if (error.code !== 'ENOENT') throw error
        return undefined
      })
      if (!info) continue
      const key = folder ?? '.'
      const group = groups.get(key) ?? { folder: key, files: 0, bytes: 0 }
      group.files++
      group.bytes += info.size
      groups.set(key, group)
    }
  }
  await visit(join(root, 'Cache'))
  const folders = [...groups.values()].sort((a, b) => b.bytes - a.bytes || a.folder.localeCompare(b.folder))
  const bytes = folders.reduce((n, item) => n + item.bytes, 0)
  const files = folders.reduce((n, item) => n + item.files, 0)
  const size = (n: number) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KiB` : `${(n / 1048576).toFixed(1)} MiB`
  const summary = [`工程缓存 ${files} 个文件，${size(bytes)}`, ...folders.map(f =>
    `${f.folder === '.' ? 'Cache 根目录' : f.folder}：${f.files} 个文件，${size(f.bytes)}`)].join('\n')
  return { summary, folders, bytes, files }
}

async function preflight(open: OpenProject, sequence: Sequence, args: Record<string, unknown>) {
  const root = lanes(sequence)
  const cut = compose(open.project, { ...root, tracks: root.tracks.map(localFrames) })
  const solo = cut.tracks.some(t => laneKind(t.kind) === 'audio' && t.solo)
  const assets = new Map(open.project.assets.map(a => [a.id, a]))
  const required = new Map<string, Location[]>()
  const video: Span[] = [], gaps: Span[] = []
  const pending: Location[] = []
  const invalidLuts = new Set<string>()
  let length = 0
  const tracks = cut.tracks.map(track => {
    const clips = trackClips(track)
    if (!track.clips.length || track.generations?.length) length = Math.max(length, track.start + track.duration)
    for (const clip of clips) length = Math.max(length, clip.start + clip.duration)
    return { track, clips }
  })
  const { start, end, animation, audioOnly } = length ? exportSettings(sequence, length, args)
    : { start: 0, end: 0, animation: false, audioOnly: false }
  const overlaps = (item: { start: number; duration: number }) => item.start < end && item.start + item.duration > start
  const stem = audioOnly ? args.audioTrackId : undefined
  if (stem !== undefined && !tracks.some(({ track }) => laneKind(track.kind) === 'audio' && track.id === stem)) throw new Error('找不到要导出的音轨')
  for (const { track, clips } of tracks) {
    const audio = laneKind(track.kind) === 'audio'
    const audible = stem === undefined ? !track.muted && (!solo || track.solo) : track.id === stem
    if (audio ? animation || !audible : audioOnly || track.hidden) continue
    const lane = { sequenceId: sequence.id, sequenceName: sequence.name, trackId: track.id }
    for (const g of track.generations ?? []) {
      if (g.hidden || g.muted || !overlaps(g) || (g.selectedId && !g.preview)) continue
      pending.push({ ...lane, clipId: g.id, start: g.start, end: g.start + g.duration,
        role: g.preview && g.selectedId ? 'preview' : g.versions?.length ? 'unselected' : 'undelivered' })
    }
    for (const clip of clips) {
      if (!overlaps(clip)) continue
      const end = clip.start + clip.duration
      const pos = { ...lane, clipId: clip.id, start: clip.start, end }
      function requireAsset(id: string, role: string) {
        const locations = required.get(id) ?? []
        locations.push({ ...pos, role })
        required.set(id, locations)
      }
      requireAsset(clip.assetId, 'clip')
      if (audio) continue
      video.push({ start: clip.start, end })
      const lut = activeLutId(clip)
      if (lut) {
        requireAsset(lut, 'lut')
        const asset = assets.get(lut)
        if (asset && !isHaldLut(asset)) invalidLuts.add(lut)
      }
    }
  }
  let cursor = audioOnly ? end : start
  for (const span of video.sort((a, b) => a.start - b.start)) {
    if (span.start > cursor) gaps.push({ start: cursor, end: span.start })
    cursor = Math.max(cursor, span.end)
  }
  if (cursor < end) gaps.push({ start: cursor, end })
  const missing = []
  for (const [assetId, locations] of required) {
    const asset = assets.get(assetId)
    const info = asset && await stat(resolve(dirname(open.entry.file), asset.path)).catch(error => {
      if (error.code !== 'ENOENT' && error.code !== 'ENOTDIR') throw error
      return undefined
    })
    if (info?.isFile()) continue
    const name = asset?.name ?? open.project.deletedAssets?.find(a => a.id === assetId)?.name ?? assetId
    missing.push({ assetId, name, locations })
  }
  const issues = []
  if (!length) issues.push('时间线为空')
  if (missing.length) issues.push(`原件缺失：${missing.map(a => a.name).join('、')}`)
  if (invalidLuts.size) issues.push(`LUT 格式异常：${[...invalidLuts].map(id => assets.get(id)?.name).join('、')}`)
  if (gaps.length) issues.push(`画面空白（帧）：${gaps.map(g => `${g.start}–${g.end - 1}`).join('、')}`)
  for (const g of pending) issues.push(`${g.start} 帧：生成片段${g.role === 'preview' ? '正在预演' : g.role === 'unselected' ? '未选版' : '未交付'}（${g.clipId}）`)
  return { summary: issues.join('\n') || '导出检查：未发现异常', start, end, missing, gaps, pending, invalidLuts: [...invalidLuts] }
}

export async function videoReport(open: OpenProject, sequence: Sequence, args: Record<string, unknown>) {
  const { mode = 'preflight' } = args
  const stamp = { projectId: open.project.id, revision: open.project.revision, sequenceId: sequence.id }
  switch (mode) {
    case 'preflight': return { ...stamp, mode, ...await preflight(open, sequence, args) } as const
    case 'usage': return { ...stamp, mode, ...usage(open.project, args) } as const
    case 'cache': return { ...stamp, mode, ...await cacheReport(dirname(open.entry.file)) } as const
    default: throw new Error('请选择导出检查、素材引用或缓存统计')
  }
}
