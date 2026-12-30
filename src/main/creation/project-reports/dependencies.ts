import type { Asset, CreationProject, Director, EntityRef, OpenProject } from '../../../shared/creation'
import { assetMentions, localType, mentions, withCustomFields } from '../entities'
import { sources } from '../lanes'
import { nodeOutputs } from '../nodes'
import { readTextAsset } from '../texts'
import { trackMarks } from '../timeline'

type Location = {
  sequenceId?: string; trackId?: string; clipId?: string; markId?: string; template?: string; compositionId?: string
  assetId?: string; entityId?: string; variantId?: string; jobId?: string; nodeId?: string; folderId?: string; groupId?: string
}
export type Relation = { from: Location; role: string; label?: string; note?: string; assetId?: string; entityId?: string; variantId?: string; nodeId?: string; sequenceId?: string; trackId?: string; token?: string }
type Visit = (edge: Relation, snapshot?: Asset) => void

export const absent = (error: unknown) => ['ENOENT', 'ENOTDIR'].includes((error as NodeJS.ErrnoException).code ?? '')

// Preserve the first match used by type and track lookups.
export function firstById<T extends { id: string }>(items: T[]) {
  const index = new Map<string, T>()
  for (const item of items) if (!index.has(item.id)) index.set(item.id, item)
  return index
}

export function jobOutputs(project: CreationProject) {
  const ids = new Map(project.jobs.map(job => [job.id, new Set(job.outputIds)]))
  for (const job of project.jobs) if (job.outputId) ids.get(job.id)!.add(job.outputId)
  for (const asset of project.assets) if (asset.jobId) ids.get(asset.jobId)?.add(asset.id)
  return ids
}

// Snapshots belong to individual job inputs, never to the public relation.
export async function visitDependencies(open: OpenProject, visit: Visit) {
  const { project } = open
  function asset(from: Location, role: string, assetId?: string, snapshot?: Asset) {
    if (assetId) visit({ from, role, assetId }, snapshot)
  }
  function inline(from: Location, text: string, cast?: EntityRef[], parents?: Director['entities'][], mediaOnly = false) {
    if (!text.includes('@')) return
    // Resolve separately so one broken picker token leaves the following references visible.
    const prompt = text.replace(/@【[^【】\n]*】/gu, token => {
      try { assetMentions(project, token, item => { asset(from, 'mention', item.id); return '' }) }
      catch { visit({ from, role: 'assetMention', token }) }
      return ' '
    })
    if (mediaOnly) return
    for (const match of prompt.matchAll(/(?<![\w@])@(?=[^\s@])/g)) {
      const end = prompt.indexOf('@', match.index + 1)
      const part = prompt.slice(match.index, end < 0 ? undefined : end)
      try {
        mentions(project, { prompt: part, entities: cast, parents, materialTags: true }, ref => {
          visit({ from, role: 'mention', ...ref })
        }, () => '')
      } catch {
        // Free text can contain unrelated @ words. Only explicit picker labels identify broken links.
        const token = part.match(/^@〔[^〔〕\n]*〕|^@[^\s，。！？,!?@]+·[^\s，。！？,!?@]+/u)?.[0]
        if (token) visit({ from, role: 'entityMention', token })
      }
    }
  }
  function direction(from: Location, item: Director, ...parents: Director['entities'][]) {
    for (const id of item.assetIds ?? []) asset(from, 'reference', id)
    for (const ref of item.entities ?? []) visit({ from, role: 'cast', ...ref })
    inline(from, [item.prompt, ...Object.values(item.fields ?? {})].join('\n'), item.entities, parents)
  }
  for (const item of project.assets) {
    if (item.kind !== 'text') continue
    try { inline({ assetId: item.id }, (await readTextAsset(open, item.id)).content) }
    catch (error) { if (!absent(error)) throw error }
  }
  const types = firstById(project.types)
  for (const entity of project.entities) {
    for (const relation of entity.relations ?? []) visit({ from: { entityId: entity.id }, role: 'relation', ...relation })
    const type = withCustomFields(types.get(entity.typeId) ?? localType, entity)
    for (const look of [entity, ...entity.variants]) {
      const from = { entityId: entity.id, variantId: look === entity ? undefined : look.id }
      asset(from, 'cover', look.coverId)
      for (const id of look.assetIds ?? []) asset(from, 'reference', id)
      inline(from, look.description ?? '', undefined, undefined, true)
      for (const field of type.fields) {
        const value = look.values?.[field.name]
        if (typeof value !== 'string') continue
        if (field.kind === 'longText') inline(from, value, undefined, undefined, true)
        if (['image', 'video', 'audio'].includes(field.kind)) asset(from, field.name, value)
      }
    }
  }
  const results = jobOutputs(project)
  for (const job of project.jobs) {
    const from = { jobId: job.id }
    const { sequenceId, trackId, entities, assetIds } = job.input
    if (sequenceId) visit({ from, role: 'target', sequenceId, trackId })
    if (job.nodeId) visit({ from, role: 'target', nodeId: job.nodeId })
    const refs = new Map(job.references?.map(item => [item.id, item]))
    for (const id of new Set([...assetIds, ...refs.keys(), ...job.draft?.assetIds ?? []])) asset(from, 'input', id, refs.get(id))
    for (const id of results.get(job.id)!) asset(from, 'output', id)
    for (const ref of entities ?? []) visit({ from, role: 'cast', ...ref })
    inline(from, job.draft?.prompt ?? job.input.prompt, entities)
  }
  const selected = nodeOutputs(project)
  for (const node of project.nodes ?? []) {
    const from = { nodeId: node.id }
    asset(from, node.assetId ? 'pinned' : 'selected', selected[node.id])
    for (const take of node.audioOutputs ?? []) asset(from, 'audioOutput', take.assetId)
    for (const id of node.inputs) {
      visit({ from, role: 'upstream', nodeId: id })
      asset(from, 'input', selected[id])
    }
    inline(from, node.prompt)
  }
  for (const sequence of project.sequences) {
    const sequenceId = sequence.id
    asset({ sequenceId }, 'cover', sequence.coverId)
    for (const template of sequence.directorTemplates ?? []) {
      inline({ sequenceId, template: template.name }, Object.values(template.fields).join('\n'))
    }
    for (const composition of sequence.compositions ?? []) for (const angle of composition.angles) {
      visit({ from: { sequenceId, compositionId: composition.id }, role: 'angle', sequenceId: angle.sequenceId })
    }
    for (const track of sources(sequence)) {
      const from = { sequenceId, trackId: track.id }
      asset(from, 'script', track.scriptLink?.assetId)
      for (const clip of track.clips) {
        const position = { ...from, clipId: clip.id }
        asset(position, 'clip', clip.assetId)
        asset(position, 'script', clip.scriptLink?.assetId)
        asset(position, 'lut', clip.grade?.lutId)
      }
      for (const id of new Set([track.selectedId, ...track.versions ?? []])) asset(from, id === track.selectedId ? 'selected' : 'version', id)
      for (const id of track.director?.animaticAssetIds ?? []) asset(from, 'animatic', id)
      if (track.director) direction(from, track.director)
      const { shots, frames, cues } = trackMarks(track)
      const cast = track.director?.entities
      for (const shot of shots) direction({ ...from, markId: shot.id }, shot, cast)
      let next = 0, shotCast: Director['entities']
      for (const frame of frames) {
        while (next < shots.length) {
          const shot = shots[next]
          if ((shot.start === 0 ? track.headTrim?.opening ?? 0 : shot.start) > frame.at) break
          shotCast = shot.entities
          next++
        }
        const position = { ...from, markId: frame.id }
        asset(position, 'keyframe', frame.assetId)
        direction(position, frame, shotCast, cast)
      }
      for (const cue of cues) direction({ ...from, markId: cue.id }, {
        prompt: cue.text, fields: cue.fields, entities: cue.entity && [cue.entity]
      }, cast?.length === 1 ? cast : undefined)
    }
  }
  for (const [folderId, id] of Object.entries(project.library?.covers ?? {})) asset({ folderId }, 'cover', id)
  for (const [groupId, group] of Object.entries(project.library?.groups ?? {})) {
    for (const id of new Set([...group.ids, group.coverId])) asset({ groupId }, id === group.coverId ? 'cover' : 'version', id)
  }
}
