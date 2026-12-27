import { CREATION_LIBRARY_QUERIES, CREATION_UI_OPERATIONS } from '../../../shared/capabilities'
import type { CreationCommand, CreationGuard, OpenProject } from '../../../shared/creation'
import { byId, strings } from '../assets/common'
import { historySelection } from './generation'
import { assetReport } from '../asset-tools'
import { assetLabel, findDuplicates, imageReport } from '../duplicates'
import { inspectEntities } from '../entity-tools'
import { projectReport } from '../project-reports'
import type { CreationProjects } from '../projects'
import { textReport } from '../text-tools'

const reports = new Set<string>(CREATION_LIBRARY_QUERIES)
const windowRequests = new Set<string>(CREATION_UI_OPERATIONS)

// Select a reader before opening the project. Run it only after the revision check.
export function libraryQuery({ op, args }: CreationCommand, actor: boolean, guard: CreationGuard) {
  if (op === 'assets.duplicates') return async (open: OpenProject) => {
    const duplicates = await findDuplicates(open)
    if (!actor) return { duplicates }
    const hits = new Set<string>()
    for (const groups of [duplicates.exact, duplicates.similar]) {
      for (const group of groups) for (const id of group) hits.add(id)
    }
    return { duplicates, assets: open.project.assets.filter(a => hits.has(a.id)).map(assetLabel) }
  }
  if (op === 'assets.similar' || op === 'assets.compare') return (open: OpenProject) => imageReport(open, op, args)
  if (op === 'project.history') return async (open: OpenProject, projects: CreationProjects) => ({ report: await projects.editHistory(open, args) })
  if (!actor) return
  if (windowRequests.has(op)) return ({ project }: OpenProject) => ({
    ui: { ...args, op, projectId: project.id, revision: project.revision }
  })
  if ((args.confirmed !== true || args.preview === true) && ['assets.delete', 'history.delete', 'sequences.remove'].includes(op)) {
    return (open: OpenProject) => {
      const { assets, sequences } = open.project
      const sequence = op === 'sequences.remove' ? byId(sequences).get(String(args.sequenceId)) : undefined
      const history = op === 'history.delete' ? historySelection(open, args) : undefined
      const paths = new Set((history?.files ?? (sequence ? [] : strings(args.ids))).map(byId(assets).get).map(a => a.path))
      return { report: { preview: true, permanent: !!history, jobId: history?.job?.id,
        sequence: sequence && { id: sequence.id, name: sequence.name },
        assets: assets.filter(a => paths.has(a.path)).map(assetLabel) } }
    }
  }
  if (op === 'nodes.dependencies' || op === 'nodes.template' && args.action === 'export') return async (open: OpenProject) =>
    ({ report: (await import('../node-tools')).nodeTools(open, op, args) })
  if (op === 'assets.autoTag' && args.preview === true || op === 'assets.graph') return async (open: OpenProject) =>
    ({ report: await (await import('../asset-analysis')).assetAnalysis(open, op, args) })
  if (op === 'project.collect' || op === 'project.validate') return async (open: OpenProject) =>
    ({ report: await (await import('../project-collect')).projectCollect(open, op, args, guard) })
  if (!reports.has(op) && !(op === 'assets.batchRename' && args.preview === true)) return
  return async (open: OpenProject) => {
    switch (op) {
      case 'assets.metadata': return { report: await (await import('../media-tools')).mediaTools(open, op, args, guard) }
      case 'entities.compare':
      case 'entities.consistency': return { report: await (await import('../entity-analysis')).entityAnalysis(open, op, args) }
      case 'entities.inspect': return { report: await inspectEntities(open, args) }
      case 'assets.search':
      case 'assets.inspect':
      case 'assets.batchRename': return { report: await assetReport(open, op, args) }
      default: return { report: await (op.startsWith('text.') ? textReport : projectReport)(open, op, args) }
    }
  }
}
