import { CREATION_LIBRARY_QUERIES, CREATION_UI_OPERATIONS } from '../../../shared/capabilities'
import type { CreationCommand, OpenProject } from '../../../shared/creation'
import { assetReport } from '../asset-tools'
import { assetLabel, findDuplicates, imageReport } from '../duplicates'
import { inspectEntities } from '../entity-tools'
import { projectReport } from '../project-reports'
import type { CreationProjects } from '../projects'
import { textReport } from '../text-tools'

const reports = new Set<string>(CREATION_LIBRARY_QUERIES)
const windowRequests = new Set<string>(CREATION_UI_OPERATIONS)

// Select a reader before opening the project. Run it only after the revision check.
export function libraryQuery({ op, args }: CreationCommand, actor: boolean) {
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
  if (!actor) return
  if (windowRequests.has(op)) return ({ project }: OpenProject) => ({
    ui: { ...args, op, projectId: project.id, revision: project.revision }
  })
  if (!reports.has(op) && !(op === 'assets.batchRename' && args.preview === true)) return
  return async (open: OpenProject, projects: CreationProjects) => {
    switch (op) {
      case 'project.history': return { report: await projects.editHistory(open, args) }
      case 'entities.inspect': return { report: await inspectEntities(open, args) }
      case 'assets.search':
      case 'assets.inspect':
      case 'assets.batchRename': return { report: await assetReport(open, op, args) }
      default: return { report: await (op.startsWith('text.') ? textReport : projectReport)(open, op, args) }
    }
  }
}
