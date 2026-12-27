import { dirname } from 'node:path'
import type { CreationCommand, CreationGuard, OpenProject } from '../../../shared/creation'
import { importRendered, withCopies, type ItemProgress } from '../assets'
import { videoFolder } from '../folders'
import { lanes, owner, subject } from '../lanes'
import { applyTimelineEdit } from '../timeline'
import { editable } from '../trim'
import type { Commit } from './edit'
import type { Present } from './present'

function selectedSequence({ project }: OpenProject, id: unknown) {
  const sequence = project.sequences.find(item => item.id === id)
  if (!sequence) throw new Error('请选择视频')
  return sequence
}

interface VideoContext {
  profile: string
  commit: Commit
  present: Present
  guard: CreationGuard
  progress?: ItemProgress
}

export async function videoCommand({ op, args }: CreationCommand, open: OpenProject,
  { commit, present, guard, progress, profile }: VideoContext) {
  const { entry, project: { revision } } = open
  const { id } = entry
  switch (op) {
    case 'exchange.import': case 'exchange.export': {
      const { exchange } = await import('../exchange')
      if (op === 'exchange.export') return present(open, await exchange(open, op, args))
      let notice = ''
      const updated = await commit(async project => {
        notice = await exchange({ entry, project }, op, args)
      })
      return present(updated, notice)
    }
    case 'captions.synthesize': {
      const sequence = selectedSequence(open, args.sequenceId)
      const { voiceover } = await import('../transcribe')
      return voiceover(profile, args, guard, async file => {
        const updated = await withCopies(dirname(entry.file), copy => commit(async project => {
          await importRendered({ entry, project }, file, videoFolder(sequence.id), sequence.name + ' · 配音', copy)
        }))
        return present(updated, '配音已加入视频素材库')
      })
    }
    case 'captions.transcribe': {
      const sequence = lanes(selectedSequence(open, args.sequenceId))
      const { transcribe } = await import('../transcribe')
      const captions = await transcribe(open, sequence, args, profile, guard)
      if (!captions.length) throw new Error('未识别到语音')
      guard()
      const prior = args.replace === true ? [] : sequence.captions ?? []
      const next = { ...sequence, captions: [...prior, ...captions].sort((a, b) => a.start - b.start) }
      return present(await commit(project => {
        applyTimelineEdit(project, 'sequences.save', { sequence: next })
      }), `已识别 ${captions.length} 条字幕`)
    }
    case 'captions.import': case 'captions.export': {
      const { captionFile } = await import('../captions')
      const sequence = selectedSequence(open, args.sequenceId)
      await captionFile(sequence, op, String(args.file))
      if (op === 'captions.export') return present(open, `已导出字幕到 ${args.file}`)
      return present(await commit(project => {
        applyTimelineEdit(project, 'sequences.save', { sequence })
      }))
    }
    case 'recording.take': {
      const { recordTake } = await import('../recording')
      return present(await commit(project => recordTake({ entry, project }, args, guard)), '录音已保存到新音轨')
    }
    case 'compare': {
      const { compareFrames } = await import('../compare')
      return { comparison: await compareFrames(open, args) }
    }
    case 'clip.thumbnails': {
      const { renderClipThumbnails } = await import('../thumbnails')
      const sequenceId = String(args.sequenceId)
      guard()
      const thumbs = await renderClipThumbnails(open, sequenceId, String(args.trackId), String(args.clipId),
        args.count, args.width, args.height)
      guard()
      return { thumbs: { projectId: id, revision, sequenceId, trackId: args.trackId, clipId: args.clipId, ...thumbs } }
    }
    case 'frames.analyze': {
      const { analyzeFrames } = await import('../analysis')
      return { analysisFrames: await analyzeFrames(open, args, progress) }
    }
    case 'frames.capture': {
      const { renderPreview } = await import('../render')
      const sequenceId = String(args.sequenceId)
      const frame = Number(args.frame)
      const sequence = selectedSequence(open, sequenceId)
      const track = subject(sequence, args.trackId)
      if (args.trackId && (!track || track.kind !== 'aiVideo' || frame < track.start || frame >= track.start + track.duration)) {
        throw new Error('请选择播放头所在的视频生成片段')
      }
      if (track) editable(owner(sequence, track.id)!)
      const file = await renderPreview(open, sequenceId, frame)
      guard()
      const next = await withCopies(dirname(entry.file), copy => commit(async project => {
        const still = await importRendered({ entry, project }, file, videoFolder(sequenceId), `${sequence.name} · 第 ${frame} 帧`, copy)
        if (track) {
          applyTimelineEdit(project, 'timeline.edit', { sequenceId, edits: [{ op: 'frame.set',
            args: { trackId: track.id, at: frame - track.start, assetId: still.id } }] })
        }
      }))
      return present(next, '已将当前帧保存到素材库')
    }
    case 'video.inspect': {
      const source = lanes(selectedSequence(open, args.sequenceId))
      if (['silence', 'beats', 'levels', 'sync'].includes(String(args.mode))) {
        const { analyzeAudio } = await import('../audio-analysis')
        return { videoReport: { projectId: id, revision, sequenceId: source.id, ...await analyzeAudio(open, source, args) } }
      }
      const { videoReport } = await import('../video-report')
      return { videoReport: await videoReport(open, source, args) }
    }
    case 'mix.analyze': {
      const { renderPlayback } = await import('../render')
      const { analyzeBus } = await import('../mix')
      const sequenceId = String(args.sequenceId)
      const { file, hasAudio } = await renderPlayback(open, sequenceId)
      if (!hasAudio) throw new Error('当前视频没有可分析的音轨')
      return { analysis: { projectId: id, revision, sequenceId, ...await analyzeBus(file) } }
    }
    case 'video.prerender': {
      const { renderPlayback } = await import('../render')
      const sequenceId = String(args.sequenceId)
      const range = { start: Number(args.start), end: Number(args.end) }
      const cached = await renderPlayback(open, sequenceId, progress, range)
      return { videoReport: { projectId: id, revision, sequenceId, mode: 'prerender', ...range, ...cached,
        summary: `已缓存第 ${range.start} 至 ${range.end - 1} 帧` } }
    }
    case 'preview': case 'playback': case 'playback.live': {
      const { renderPreview, renderPlayback, livePlan } = await import('../render')
      const sequenceId = String(args.sequenceId)
      guard()
      if (op === 'preview') {
        const frame = Number(args.frame)
        const file = await renderPreview(open, sequenceId, frame)
        return { preview: { projectId: id, revision, sequenceId, frame, file } }
      }
      const useProxies = args.useProxies === true
      const source = useProxies ? await (await import('../proxies')).withProxies(open) : open
      const playback = { projectId: id, revision, sequenceId, useProxies }
      if (op === 'playback.live') {
        const compositionId = args.compositionId as string | undefined
        const live = livePlan(source, sequenceId, compositionId, Number(args.start ?? 0), Number(args.maxSide ?? 960), args.gpu === true)
        return { playback: { ...playback, compositionId, live, hasAudio: !!live.audio } }
      }
      return { playback: { ...playback, ...await renderPlayback(source, sequenceId, progress) } }
    }
    default: throw new Error('未知创作操作')
  }
}
