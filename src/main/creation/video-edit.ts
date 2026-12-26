import type { Asset, CreationProject, Sequence } from '../../shared/creation'
import { lanes } from './lanes'
import { applyMotion } from './motion-edit'
import { applyClipSources, commitSequence } from './timeline'
import { closeGaps, group, insert, removeSilence, replace, split } from './video-edit/clips'
import { mark } from './video-edit/markers'
import { attributes, duck, gain, keyframes } from './video-edit/properties'
import { targets, type Args } from './video-edit/shared'

// Only insert and replace report new media. All other parts retain their existing stream membership.
function edit(seq: Sequence, args: Args, isImage: (assetId: string) => boolean) {
  switch (args.action) {
    case 'markers.set': case 'markers.remove': case 'markers.beats': return mark(seq, args)
    case 'keyframes.set': case 'keyframes.remove': case 'keyframes.move': case 'keyframes.copy': return keyframes(seq, args)
    case 'keyframes.preset':
      for (const target of targets(seq, args)) keyframes(seq, args, target)
      return
    case 'audio.duck': return duck(seq, args)
    case 'clips.copyAttributes': case 'clips.setAttributes': return attributes(seq, args)
    case 'audio.gain': return gain(seq, args)
    case 'clips.splitAtMarkers': return split(seq, args, isImage)
    case 'clips.group': case 'clips.ungroup': return group(seq, args)
    case 'clips.insert': return insert(seq, args, isImage)
    case 'clips.closeGaps': return closeGaps(seq, args)
    case 'clips.removeSilence': return removeSilence(seq, args, isImage)
    case 'clips.replace': return replace(seq, args)
    case 'motion.stabilize': case 'motion.reframe': case 'motion.mask': return applyMotion(seq, args)
    default: throw new Error(`未知视频编辑操作：${args.action}`)
  }
}

/** Edit an isolated sequence without publishing it or resolving new media. */
export function editVideo(sequence: Sequence, args: Args): Sequence {
  const seq = structuredClone(lanes(sequence))
  const images = new Set(Array.isArray(args.imageAssetIds) ? args.imageAssetIds : [])
  edit(seq, args, id => images.has(id))
  return seq
}

/** The workspace supplies normalized lanes and the batch's current asset index. */
export function applyVideoEdit(project: CreationProject, args: Record<string, unknown>, assets: Map<string, Asset>, privateDraft = false): void {
  const source = project.sequences.find(s => s.id === args.sequenceId)
  if (!source) throw new Error('请选择视频')
  // CreationProjects.edit already owns an isolated draft. Keep an independent
  // before-image only when the lock comparison needs it or a caller owns the input.
  const sequence = privateDraft && !source.tracks.some(t => t.locked) ? source : structuredClone(source)
  const changes = edit(sequence, args, id => assets.get(id)?.kind === 'image')
  if (changes) applyClipSources(sequence, assets, changes)
  commitSequence(project, sequence, assets)
}
