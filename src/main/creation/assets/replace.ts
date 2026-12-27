import { randomUUID } from 'node:crypto'
import { dirname, join } from 'node:path'
import type { Asset, CreationProject, OpenProject } from '../../../shared/creation'
import { assetDestination, assetDirectories, primary } from '../folders'
import { independentCopy, withCopies, type Copy } from './files'
import { byId, original } from './common'
import { stageMedia } from './imports'

// The library ID stays with editable references. Only output receipts own the old take.
async function preserveOutput(project: CreationProject, previous: Asset, root: string, copy: Copy) {
  const { id } = previous
  const producers = project.jobs.filter(job => job.outputId === id || job.outputIds?.includes(id) || job.id === previous.jobId)
  const audio = project.nodes?.flatMap(node => node.audioOutputs?.filter(take => take.assetId === id) ?? []) ?? []
  if (!producers.length && !audio.length) return
  const folder = assetDestination(project, primary(previous))
  const path = await copy(join(root, previous.path), assetDirectories(project).get(folder.id))
  const take = independentCopy(previous, randomUUID(), path, folder)
  if (producers.length) take.jobId = previous.jobId ?? producers[0].id
  project.assets.push(take)
  for (const job of producers) {
    if (job.outputIds) job.outputIds = job.outputIds.map(key => key === id ? take.id : key)
    if (job.outputId === id) job.outputId = take.id
    else job.outputId ??= job.outputIds?.[0] ?? take.id
  }
  for (const item of audio) item.assetId = take.id
}

export async function withReplacement(open: OpenProject, args: Record<string, unknown>,
  publish: (draft: CreationProject, id: string) => Promise<OpenProject>) {
  const draft = structuredClone(open.project)
  const index = draft.assets.findIndex(asset => asset.id === args.id)
  if (index < 0 || typeof args.path !== 'string') throw new Error('请选择素材和替换文件')
  const previous = draft.assets[index]
  // Pin older generation inputs that only recorded IDs, as for relinking.
  const legacy = draft.jobs.filter(job => !job.references?.length && job.input.assetIds.includes(previous.id))
  if (legacy.length) {
    const library = byId(draft.assets).index
    for (const job of legacy) {
      const refs = job.input.assetIds.map(id => library.get(id))
      if (refs.every(asset => asset !== undefined)) job.references = refs.map(original)
    }
  }
  const root = dirname(open.entry.file)
  const file = args.path
  return withCopies(root, async copy => {
    const [replacement] = await stageMedia(open, [file], { previous, transaction: copy })
    draft.assets[index] = replacement
    await preserveOutput(draft, previous, root, copy)
    return publish(draft, previous.id)
  })
}

// Keep shared originals and frozen job inputs available even across undo/redo.
export function replacedPath(before: CreationProject, project: CreationProject, id: string) {
  const path = before.assets.find(asset => asset.id === id)?.path
  if (path && !project.assets.some(asset => asset.path === path)
    && !project.jobs.some(job => job.references?.some(ref => ref.path === path))) return path
}
