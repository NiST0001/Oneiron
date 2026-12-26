import type { CreationActor, CreationCommand, CreationGrant, CreationGuard, OpenProject } from '../../../shared/creation'
import { assetLayout, defaultCanvas, defaultFavorites } from '../folders'
import { lanes } from '../lanes'
import { projectView } from '../library'
import { nodeOutputs } from '../nodes'
import type { CreationProjects } from '../projects'

export type Grants = Record<string, CreationGrant[]>
export type Present = ReturnType<typeof projectPresenter>

export function projectPresenter(projects: CreationProjects, { op, args }: CreationCommand, guard: CreationGuard,
  grants: Grants, actor: CreationActor | undefined, permission: (id: string) => CreationGrant | undefined) {
  const sync = !actor && ['open', 'import', 'relocate', 'unpack', 'copy'].includes(op)
  return async (open: OpenProject, notice?: string) => {
    let retryDisk = false
    if (sync && !open.project.entityFolders) {
      try { open = await projects.upgradeEntityFolders(open, guard) }
      catch (error) {
        guard()
        notice = '实体素材尚未整理，重新打开工程时重试：' + String(error)
      }
    }
    if (sync && open.project.entityFolders && !(op === 'open' && args.committedRevision === open.project.revision)) {
      const synced = await projects.syncDisk(open, guard)
      open = synced.open
      retryDisk = synced.retry
      if (synced.errors.length) notice = synced.errors.join('\n')
    }
    const { id } = open.entry
    const history = projects.history(id)
    const backupError = projects.backupError(id)
    if (backupError) notice = [notice, backupError].filter(Boolean).join('\n')
    const project = { ...open.project, sequences: open.project.sequences.map(lanes) }
    if (actor) return { project, ...history, notice, ...(op === 'open' && { assetTree: assetLayout(project).tree }), directGeneration: permission(id)?.directGeneration === true,
      nodeCanvases: project.nodeCanvases ?? [defaultCanvas], nodeOutputs: nodeOutputs(project) }
    project.nodeCanvases ??= [defaultCanvas]
    const savePosition = args.position && ['save', 'timeline.edit', 'sequences.save', 'video.edit', 'captions.transcribe'].includes(op)
    const videoPosition = await (savePosition ? projects.savePosition(project, args.position, guard)
      : projects.position(project)).catch(error => {
      // The edit already committed. A local viewing preference has its own outcome.
      notice = [notice, `剪辑位置：${error.message}`].filter(Boolean).join(' · ')
    })
    // GPUI merges partial replies. Explicitly clear the other project's editor credit on a fresh project.
    const layout = assetLayout(project)
    const folders = [...layout.folders].map(([id, name]) => ({ id, name }))
    return { ...projectView({ ...open, project }), assetFolders: folders, assetTree: layout.tree,
      folderFavorites: project.folderFavorites ?? defaultFavorites, assetDirectories: Object.fromEntries(layout.directories),
      nodeOutputs: nodeOutputs(project), videoPosition, entries: await projects.list(), grants: grants[id] ?? [],
      ...history, lastEdit: history.lastEdit ?? null, notice, ...(retryDisk && { retryDisk }) }
  }
}
