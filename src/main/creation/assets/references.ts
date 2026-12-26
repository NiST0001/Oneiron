import type { CreationEntity, CreationProject, Director, EntityLook, EntityType, Sequence } from '../../../shared/creation'
import { assetMentions, withCustomFields } from '../entities'
import { sources } from '../lanes'
import { trackMarks } from '../timeline'

// Remap explicit inline references only, never bare IDs in prose.
export function inlineMedia(project: CreationProject, ref: (id: string) => string, missing?: 'keep' | 'remove') {
  return (text: string) => assetMentions(project, text, (item, title) => `@【${title}#${ref(item.id).slice(0, 8)}】`, missing)
}

export function entityMedia(project: CreationProject, entity: CreationEntity, type: EntityType | undefined, ref: (id: string) => string, missing?: 'keep') {
  const combined = type && withCustomFields(type, entity)
  for (const look of [entity, ...entity.variants]) lookMedia(project, look, combined, ref, missing)
}

export function lookMedia(project: CreationProject, look: Partial<EntityLook>, type: EntityType | undefined, ref: (id: string) => string, missing?: 'keep' | 'remove') {
  const inline = inlineMedia(project, ref, missing)
  if (look.description) look.description = inline(look.description)
  if (look.coverId) look.coverId = ref(look.coverId)
  if (look.assetIds) look.assetIds = look.assetIds.map(ref)
  for (const field of type?.fields ?? []) {
    const value = look.values?.[field.name]
    if (field.kind === 'longText' && look.values && typeof value === 'string') look.values[field.name] = inline(value)
    if (field.kind !== 'image' && field.kind !== 'video' && field.kind !== 'audio') continue
    if (look.values && typeof value === 'string' && value) look.values[field.name] = ref(value)
  }
}

export function sequenceMedia(project: CreationProject, sequence: Sequence, ref: (id: string) => string, keepTakes = false) {
  const inline = inlineMedia(project, ref)
  function fields(values?: Director['fields']) {
    if (values) for (const [key, value] of Object.entries(values)) values[key] = inline(value)
  }
  for (const template of sequence.directorTemplates ?? []) fields(template.fields)
  if (sequence.coverId) sequence.coverId = ref(sequence.coverId)
  const all = sources(sequence)
  const pictures = keepTakes && new Set(all.filter(t => t.kind === 'aiVideo').map(t => t.id))
  for (const track of all) {
    if (!keepTakes) {
      if (track.versions) track.versions = track.versions.map(ref)
      if (track.selectedId) track.selectedId = ref(track.selectedId)
    }
    for (const clip of track.clips) {
      if (pictures && track.kind === 'audio' && clip.link && pictures.has(clip.link)) continue
      clip.assetId = ref(clip.assetId)
      if (clip.grade?.lutId) clip.grade = { ...clip.grade, lutId: ref(clip.grade.lutId) }
    }
    if (track.director?.animaticAssetIds) track.director.animaticAssetIds = track.director.animaticAssetIds.map(ref)
    const { frames, shots, cues } = trackMarks(track)
    for (const cue of cues) { cue.text = inline(cue.text); fields(cue.fields) }
    for (const frame of frames) frame.assetId = ref(frame.assetId)
    for (const direction of [track.director, ...shots, ...frames]) {
      if (!direction) continue
      direction.prompt = inline(direction.prompt)
      fields(direction.fields)
      if (direction.assetIds) direction.assetIds = direction.assetIds.map(ref)
    }
  }
}
