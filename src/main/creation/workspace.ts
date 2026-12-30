import { readFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { editEntities } from './entity-tools'
import { editText } from './text-tools'
import { parallelSnapshot } from './workspace/operations'
import { libraryQuery } from './workspace/query'
import { edit, localEdits, type Commit } from './workspace/edit'
import { generate, deleteHistory } from './workspace/generation'
import { projectPresenter, type Grants } from './workspace/present'
import { videoCommand } from './workspace/video'
import type { ScheduleExport } from './render/delivery'
import type { CreationActor, CreationCommand, CreationGrant, CreationGuard, GenerationJob, ProjectEntry } from '../../shared/creation'
import { writeAtomicJson } from '../atomic-json-file'
import { applyAssetEdit, updateTags, folderDeletion, ownEntityMedia, transferAssets, withCopies, type ItemProgress } from './assets'
import { trackSelection } from './assets-track'
import { batchRename } from './assets/batch-rename'
import { organizeAssets } from './library-meta'
import { createAssetFolder, defaultCanvas, editFolder } from './folders'
import { applyEntityEdit } from './entities'
import { hoverPreview, libraryHome, sequencePoster } from './library'
import { editNodes } from './nodes'
import { CreationProjects } from './projects'
import { applyTextEdit, readTextAsset, type TextSaved } from './texts'

const matches = (a: CreationActor, b: CreationActor) => a.kind === b.kind && a.id === b.id

function resolveEntry(entries: ProjectEntry[], key: unknown) {
  const byId = entries.find(item => item.id === key)
  if (byId) return byId
  const named = entries.filter(item => item.name === key)
  if (named.length > 1) throw new Error(`工程重名，请指定 ID：${named.map(item => item.id).join('、')}`)
  if (!named.length) throw new Error('找不到可用工程，请检查工程名称或授权')
  return named[0]
}

export class CreationWorkspace {
  private readonly projects: CreationProjects
  private readonly grantsFile: string

  constructor(private readonly userData: string, private readonly watch?: (entry: ProjectEntry, job: GenerationJob) => void, backupLimit?: () => number) {
    this.projects = new CreationProjects(userData, backupLimit)
    this.grantsFile = join(userData, 'creation', 'grants.json')
  }

  async syncDisk(id: string, guard: CreationGuard, dirty?: ReadonlySet<string>): Promise<{ revision?: number; notice?: string; retry?: boolean } | undefined> {
    const open = await this.projects.open(id)
    if (!open.project.entityFolders) return
    const synced = await this.projects.syncDisk(open, guard, dirty)
    return { revision: synced.open.project.revision, notice: [...synced.errors, this.projects.backupError(id)].filter(Boolean).join('\n'), retry: synced.retry }
  }

  async collect(entry: ProjectEntry, job: GenerationJob, guard: CreationGuard) {
    const { collectVisual } = await import('./generation')
    return collectVisual(this.projects, entry, job, guard)
  }

  private async permissions(): Promise<Grants> {
    try { return JSON.parse(await readFile(this.grantsFile, 'utf8')) }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
      return {}
    }
  }

  async run(command: CreationCommand, guard: CreationGuard, actor?: CreationActor, progress?: ItemProgress,
    schedule?: ScheduleExport) {
    const { op, args } = command
    const projects = this.projects
    if (op === 'home' && !actor) return libraryHome(projects)
    if (op === 'hover' && !actor) return { hover: await hoverPreview(projects, args) }
    if (op === 'providers') {
      const { providerCapabilities } = await import('./providers')
      return { providers: await providerCapabilities() }
    }
    const grants = await this.permissions()
    const permission = (id: string) => actor && grants[id]?.find(item => matches(item, actor))
    const present = projectPresenter(projects, command, guard, grants, actor, permission)
    guard()
    switch (op) {
      case 'create': return present(await projects.create(String(args.directory ?? ''), String(args.name ?? '')))
      case 'relocate': case 'import': return present(await projects.register(String(args.file), op === 'relocate' ? String(args.projectId) : undefined))
      case 'unpack': {
        const { unpackProject } = await import('./archive')
        const file = await unpackProject(String(args.file), String(args.directory), progress)
        return present(await projects.register(file))
      }
      case 'forgetRecent':
        await projects.forgetRecent(String(args.projectId))
        return libraryHome(projects)
    }

    const entries = (await projects.list()).filter(entry => !actor || permission(entry.id))
    if (op === 'home') return { entries: entries.map(({ id, name }) => ({ id, name })) }
    const entry = resolveEntry(entries, args.projectId)
    const { id } = entry
    const caller = permission(id)
    if (actor && args.remote === true && (op === 'captions.transcribe' || op === 'captions.synthesize') && !caller?.directGeneration) {
      throw new Error('使用外部语音接口需工程直接生成授权')
    }
    const origin = caller ? `${caller.kind === 'bot' ? '智能体' : '会话'} · ${caller.name}` : 'window'
    guard()
    if (op === 'text.read' && !actor) {
      const open = await projects.open(id)
      return { text: await readTextAsset(open, String(args.assetId)), projectId: id, revision: open.project.revision }
    }
    if (!actor && op === 'deletePreview') {
      const { project } = await projects.readEntry(entry)
      return { deletion: { projectId: id, file: entry.file, revision: project.revision,
        videos: project.sequences.length, assets: project.assets.length } }
    }
    if (op === 'open') return present(await projects.open(id, !actor))
    if (op === 'grants.set' && !actor) {
      const updated = { ...grants, [id]: args.grants as CreationGrant[] }
      await writeAtomicJson(this.grantsFile, updated, guard)
      return { grants: updated[id] }
    }
    const revision = args.revision as number
    const commit: Commit = (apply, merge) => projects.edit(id, revision, origin, apply, guard, merge)
    if (op === 'preview' && !actor && args.poster === true) {
      return { poster: await sequencePoster(projects, entry, revision, String(args.sequenceId)) }
    }
    if (op === 'text.save' || op === 'text.create' || op === 'text.replace') {
      let meta: TextSaved | undefined
      const saved = await commit(async (project, _moves, texts) => {
        meta = await (actor ? editText : applyTextEdit)({ entry, project }, op, args, texts)
      }, op !== 'text.create')
      const view = await present(saved, op === 'text.create' ? '已新建文本' : '文本已保存')
      return { ...view, ...(meta ? { text: meta } : {}) }
    }
    if (op === 'assets.organize' || op === 'assets.versions') {
      return present(await commit(project => organizeAssets(project, args)))
    }
    if (op === 'assets.batchRename' && (!actor || args.preview !== true)) {
      return present(await commit((project, moves) => batchRename(project, args, moves)))
    }
    if (op === 'assets.copy' || op === 'assets.move') {
      return present(await commit(project => applyAssetEdit({ entry, project }, op, args, progress)))
    }
    if (op === 'assets.createFolder') {
      let createdFolder = ''
      const result = await commit(project => {
        createdFolder = createAssetFolder(project, String(args.name ?? ''), args.parent as string | undefined)
      })
      return { ...await present(result), createdFolder }
    }
    if (op === 'entities.tags') {
      return present(await commit(project => updateTags(project, args, true)))
    }
    if (op === 'entities.link' || op === 'entities.display' && !actor) {
      return present(await commit(project => applyEntityEdit(project, op, args)))
    }
    if (op === 'folders.edit') {
      return present(await commit(project => editFolder(project, args)))
    }
    const query = libraryQuery(command, !!actor, guard)
    if (op === 'sequences.remove' && !query) {
      const updated = await commit(project => {
        const index = project.sequences.findIndex(s => s.id === args.sequenceId)
        if (index < 0) throw new Error('找不到要删除的视频')
        const parent = project.sequences.find(s => s.compositions?.some(part =>
          part.angles.some(angle => angle.sequenceId === args.sequenceId)))
        if (parent) throw new Error(`请先在「${parent.name}」中移除此视频的机位引用`)
        project.sequences.splice(index, 1)
      })
      return actor ? present(updated) : { ...await present(updated), ...await libraryHome(projects) }
    }
    if (op === 'nodes.edit') {
      return present(await commit(project => editNodes(project, args.edits)))
    }
    if (op === 'undo' || op === 'redo') return present(await projects[op](id, revision, guard))
    const entityEdit = op === 'entities.batch' || op === 'entities.removeFields' || op === 'entities.variants' || op === 'entities.fromAssets'
    const analyze = op === 'entities.merge' || op === 'entities.extract'
    if (entityEdit || analyze || op === 'entities.save' || op === 'batch') {
      let report: unknown
      const imports = !actor && op === 'entities.save' && Array.isArray(args.imports) ? args.imports : []
      const saved = await withCopies(dirname(entry.file), copy => commit(async (project, moves, texts) => {
        const previous = new Set(project.entities)
        const draft = { entry, project }
        if (analyze) report = await (await import('./entity-analysis')).entityAnalysis(draft, op, args, moves, texts)
        else if (entityEdit) await editEntities(draft, op, args)
        else await edit(draft, command, moves, progress)
        const changed = project.entities.filter(entity => !previous.has(entity))
        if (changed.length) await ownEntityMedia(draft, changed, copy, imports)
      }, true))
      return { ...await present(saved), ...(analyze && { report }) }
    }
    const merge = localEdits.includes(op)
    if (merge || op === 'rename' || op === 'assets.import' || op === 'assets.relink') {
      const open = await commit((project, moves) => edit({ entry, project }, command, moves, progress), merge)
      return present(open)
    }
    if (op === 'nodes.audio') {
      const { renderNodeAudio } = await import('./nodes-audio')
      return present(await commit(project =>
        renderNodeAudio({ entry, project }, args.nodeId, args.join === true, guard)), '音频已加入素材库')
    }
    if (!query && ['assets.contactSheet', 'assets.convert', 'assets.extractAudio'].includes(op)) {
      const { mediaTools } = await import('./media-tools')
      let report: unknown
      const saved = await withCopies(dirname(entry.file), copy => commit(async project => {
        report = await mediaTools({ entry, project }, op, args, guard, copy)
      }))
      return { ...await present(saved), report }
    }
    if (!query && ['assets.autoTag', 'nodes.layout', 'nodes.duplicate', 'nodes.template'].includes(op)) {
      let report: unknown
      const saved = await commit(async project => {
        const draft = { entry, project }
        if (op.startsWith('nodes.')) report = (await import('./node-tools')).nodeTools(draft, op, args)
        else report = await (await import('./asset-analysis')).assetAnalysis(draft, op, args)
      })
      return { ...await present(saved), report }
    }
    const snapshot = query !== undefined || parallelSnapshot(op, !!actor)
    const open = snapshot ? await projects.readEntry(entry) : await projects.open(id)
    // Background delivery can publish between a window read and its turn in the queue.
    // The account catalog has no timeline input. Other reads must use a matching snapshot.
    if (open.project.revision !== revision && !(op === 'providers.models' && !actor)) {
      const staleProject = { id, revision: open.project.revision }
      if (!actor && (op === 'playback.live' || op === 'generate.preview' || op === 'clip.thumbnails')) return { staleProject }
      throw Object.assign(new Error('工程版本已更新，请刷新后再操作'), { staleProject })
    }
    guard()
    if (query) return { projectId: id, revision, ...await query(open, projects) }
    switch (op) {
      case 'nodes.switch': {
        const canvas = (open.project.nodeCanvases ?? [defaultCanvas]).find(c => c.id === args.canvasId)
        if (!canvas) throw new Error('请重新选择画布')
        return { ...await present(open), canvasId: canvas.id }
      }
      case 'deleteProject': {
        if (actor || args.projectId !== id || args.file !== entry.file) throw new Error('请在创作窗口重新确认工程路径')
        await projects.deleteProject(open)
        delete grants[id]
        await writeAtomicJson(this.grantsFile, grants)
        return { ...await libraryHome(projects), deletedProject: id, deletion: null }
      }
      case 'folders.deletePreview':
      case 'folders.delete': {
        if (actor) throw new Error('请在创作窗口删除文件夹')
        const preview = op === 'folders.deletePreview'
        if (!preview) await projects.backup(open)
        const result = await folderDeletion(open, String(args.id), preview, args.extra)
        return preview ? result : present(await projects.checkpoint(open), result.notice)
      }
      case 'history.delete': {
        const notice = await deleteHistory(open, args)
        return present(await projects.checkpoint(open), notice)
      }
      case 'assets.replace': return present(await projects.replaceMedia(open, args, origin, guard))
      case 'assets.delete': {
        const deleted = await projects.deleteMedia(open, args.ids, origin, guard)
        return present(deleted.open, deleted.notice)
      }
      case 'save':
        await projects.backup(open)
        await writeAtomicJson(entry.file, open.project, guard)
        return present(open)
      case 'copy': return present(await projects.copy(id, String(args.directory ?? ''), String(args.name ?? '')))
      case 'pack': {
        const { packProject } = await import('./archive')
        await packProject(open, String(args.file), progress)
        return present(open, `已打包到 ${args.file}`)
      }
      case 'transfer': {
        const target = resolveEntry(entries, args.targetId)
        if (id === target.id) throw new Error('请选择其他工程')
        const dest = await projects.open(target.id)
        const source = args.trackId === undefined ? open : trackSelection(open, args)
        const selection = args.trackId === undefined ? args : { sequenceIds: [source.project.sequences[0].id] }
        const transferred = await projects.edit(target.id, dest.project.revision, origin,
          project => transferAssets(source, { entry: target, project }, selection, progress), guard)
        return present(actor ? transferred : open, `已复制到「${target.name}」`)
      }
      case 'proxies.list': case 'proxies.build': case 'proxies.clear': case 'proxies.relink': {
        const { proxyAction } = await import('./proxies')
        if (op !== 'proxies.relink') return { proxies: await proxyAction(open, op, args, progress) }
        const updated = await commit(async project => {
          await proxyAction({ entry, project }, op, args, progress)
        })
        return { ...await present(updated, '已重连素材'), proxies: await proxyAction(updated, 'proxies.list', {}) }
      }
      case 'generate.preview': {
        const { previewGeneration } = await import('./generation')
        return { generationPreview: await previewGeneration(open, args) }
      }
      case 'nodes.run':
      case 'generate.submit': case 'generate.prepare': case 'generate.confirm': case 'generate.cancel': case 'generate.status': case 'generate.attach': {
        const run = op === 'nodes.run' ? (await import('./workspace/node-run')).runNodes : generate
        return run(command, open, { projects, origin, guard, present, caller,
          watch: actor ? job => this.watch?.(entry, job) : undefined })
      }
      case 'previews.rebuild': {
        const { rebuildPreviews } = await import('./media')
        await rebuildPreviews(open, args.ids as string[] | undefined, progress)
        return present(open, '已补齐可用素材的预览')
      }
      case 'providers.models': {
        const { providerModels } = await import('./providers')
        return { modelCatalog: await providerModels(args.provider, args.kind, guard, args.model) }
      }
      case 'render': case 'render.batch': {
        const { deliver } = await import('./render/delivery')
        const snapshot = actor ? await present(open) : undefined
        const notice = await deliver(open, command, guard, progress, schedule)
        if (snapshot) return { ...snapshot, notice: [notice, snapshot.notice].filter(Boolean).join('\n') }
        return schedule ? { notice } : present(open, notice)
      }
      default: return videoCommand(command, open, { commit, present, guard, progress, profile: this.userData })
    }
  }
}
