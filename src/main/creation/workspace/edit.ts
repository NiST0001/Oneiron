import { CREATION_BATCH_OPERATIONS } from '../../../shared/capabilities'
import type { Asset, CreationCommand, OpenProject } from '../../../shared/creation'
import { applyAssetEdit, type AssetRename, type ItemProgress } from '../assets'
import { applyEntityEdit } from '../entities'
import { lanes } from '../lanes'
import type { CreationProjects } from '../projects'
import { applyTimelineEdit } from '../timeline'

// Bind the initiating project, revision, origin and guard once per command.
export type Commit = (apply: Parameters<CreationProjects['edit']>[3], merge?: boolean) => Promise<OpenProject>
export const localEdits: readonly string[] = CREATION_BATCH_OPERATIONS

// One draft and one lazily built media index per transaction. Asset updates may
// replace records, so rebuild the index on the next operation that needs it.
export async function edit(draft: OpenProject, { op, args }: CreationCommand, moves: AssetRename[], progress?: ItemProgress,
  batch: { assets?: Map<string, Asset> } = {}) {
  switch (op) {
    case 'rename': draft.project.name = String(args.name ?? ''); return
    case 'types.save': case 'entities.save': case 'entities.remove': return applyEntityEdit(draft.project, op, args)
    case 'video.edit': case 'sequences.save': case 'timeline.edit': {
      const assets = batch.assets ??= new Map(draft.project.assets.map(a => [a.id, a]))
      const id = op === 'sequences.save' ? (args.sequence as { id?: string }).id : args.sequenceId
      const sequences = draft.project.sequences
      const index = sequences.findIndex(s => s.id === id)
      // Materialize the same lane IDs shown on open, including in an old project.
      if (index >= 0) sequences[index] = lanes(sequences[index])
      if (op === 'video.edit') {
        const { applyVideoEdit } = await import('../video-edit')
        applyVideoEdit(draft.project, args, assets, true)
      } else applyTimelineEdit(draft.project, op, args, assets)
      const saved = index < 0 ? sequences.length - 1 : index
      sequences[saved] = lanes(sequences[saved])
      return
    }
    case 'assets.import': case 'assets.relink': case 'assets.update': return applyAssetEdit(draft, op, args, progress, moves)
    case 'batch': {
      if (!Array.isArray(args.edits) || !args.edits.length) throw new Error('请指定一组编辑')
      for (const command of args.edits) {
        if (!localEdits.includes(command.op)) throw new Error(`此操作需单独执行：${command.op}`)
        if (command.op === 'assets.update') batch.assets = undefined
        await edit(draft, command, moves, progress, batch)
      }
      return
    }
    default: throw new Error('未知创作操作')
  }
}
