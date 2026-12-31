import { randomUUID } from 'node:crypto'
import { cp, mkdir, readFile, readdir, rm, rmdir, unlink } from 'node:fs/promises'
import { basename, dirname, join, resolve } from 'node:path'
import { isDeepStrictEqual as equal } from 'node:util'
import { backupDirectory, backupProject } from './backups'
import { DEFAULT_BACKUP_LIMIT, PROJECT_EXT, type CreationGuard, type CreationProject, type OpenProject, type ProjectEntry, type Sequence } from '../../shared/creation'
import { writeAtomicJson } from '../atomic-json-file'
import { copyContents, createDirectories, ownEntityMedia, withCopies, removeProjectMedia, syncAssetTree, withAssetRenames, type AssetRename } from './assets'
import { assetRoot, restoreJobPaths, withFileMoves } from './assets/files'
import { deleteAssets } from './assets/deletion'
import { withReplacement, replacedPath } from './assets/replace'
import { assetDirectories, defaultCanvas, reconcileFolders } from './folders'
import { publishedIndex, type DiskIndex } from './disk-identity'
import { reconcileDisk } from './disk-sync'
import { publishEntityFiles, type EntityFile } from './entity-files'
import { builtinTypes, migrateEntityTypes } from './entities'
import { lanes, subject } from './lanes'
import { reconcileLibrary } from './library-meta'
import { withTextWrites, type TextWrite } from './texts'
import { alignClips, checkTrackLocks } from './timeline'

// A revision owns two linked stacks. Each edit (including a batch) adds one inverse
// with its original actor. Undo and redo move one step and publish a new revision.
type Direction = 'undo' | 'redo'
export interface EditInfo { origin: string; action: 'edit' | Direction; revision: number; updatedAt: number }
interface Cursor { undo?: string; redo?: string; lastEdit?: EditInfo }
type StoredMedia = { path: string; key: string }
interface Step extends Cursor { origin?: string; before: CreationProject; next?: string; moves?: AssetRename[]; texts?: TextWrite[]; media?: StoredMedia[]; replacedId?: string }
const revisionKey = (project: CreationProject) => `${project.revision}-${project.updatedAt}`

function stepInfo(step: Step, key: string): EditInfo | undefined {
  if (step.lastEdit) return step.lastEdit
  if (!step.origin) return
  const [revision, updatedAt] = key.split('-').map(Number)
  return { origin: step.origin, action: step.redo === key ? 'undo' : 'edit', revision, updatedAt }
}

type Position = { frame: number; trackId: string; zoom: number }
export interface VideoPosition { projectId: string; last: string; sequences: Record<string, Position> }

// The playhead belongs to the whole cut, including gaps and nested compositions.
function onTimeline(sequence: Sequence, { frame, trackId, zoom }: Position): Position {
  let end = 0
  for (const track of sequence.tracks) {
    const blocks = [...track.clips, ...track.generations ?? []]
    for (const item of blocks.length ? blocks : [track]) end = Math.max(end, item.start + item.duration)
  }
  for (const part of sequence.compositions ?? []) end = Math.max(end, part.start + part.duration)
  const track = subject(sequence, trackId) ?? sequence.tracks[0]
  return { frame: Math.max(0, Math.min(frame, end - 1)), trackId: track?.id ?? '', zoom }
}

function positionView(project: CreationProject, saved: VideoPosition): VideoPosition {
  const positions = new Map<string, Position>()
  for (const sequence of project.sequences) {
    const position = saved.sequences[sequence.id]
    if (position) positions.set(sequence.id, onTimeline(sequence, position))
  }
  return { projectId: project.id, last: positions.has(saved.last) ? saved.last : '', sequences: Object.fromEntries(positions) }
}

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function keyed(value: unknown): value is { id: string }[] {
  return Array.isArray(value) && value.every(item => typeof item?.id === 'string')
}

// Keep the chosen order, inserting independent additions before their next shared neighbour.
function weave(first: string[], second: string[]): string[] {
  const present = new Set(first)
  const before = new Map<string, string[]>()
  let pending: string[] = []
  for (const id of second) {
    if (!present.has(id)) pending.push(id)
    else if (pending.length) { before.set(id, pending); pending = [] }
  }
  return first.flatMap(id => [...(before.get(id) ?? []), id]).concat(pending)
}

// Apply only the fields changed by this edit. A stale edit reports competing writes;
// an inverse yields to newer checkpoint facts, including an already submitted job.
function rebase(base: CreationProject, edited: CreationProject, latest: CreationProject, restoring = false): CreationProject {
  function conflict(path: string, old: unknown, next: unknown, live: unknown) {
    const show = (value: unknown) => value === undefined ? '无' : record(value) ? value.name ?? '对象' : JSON.stringify(value)
    throw new Error(`工程版本冲突：${path}（原值 ${show(old)}，当前 ${show(live)}，本次 ${show(next)}），请重新打开`)
  }
  function apply(path: string, old: unknown, next: unknown, live: unknown, collection?: string): unknown {
    if (equal(old, next) || equal(next, live)) return live
    if (equal(old, live)) return next
    if (restoring && collection === 'sequences' && old && next && live) {
      // A take delivered after a move belongs to the same ID on either lane.
      // Merge membership independently of content, then align the new soundtrack.
      const cuts = [old, next, live] as Sequence[]
      if (cuts.some(s => s.tracks.some(t => t.generations?.length))) {
        const [a, b, c] = cuts.map(s => {
          const cut = lanes(s)
          return {
            cut: { ...cut, tracks: cut.tracks.map(t => t.generations
              ? { ...t, generations: t.generations.map(({ id }) => ({ id })) } : t) },
            takes: cut.tracks.flatMap(t => t.generations ?? [])
          }
        })
        const merged = structuredClone(apply(path, a, b, c) as typeof a)
        const takes = new Map(merged.takes.map(g => [g.id, g]))
        const cut = { ...merged.cut, tracks: merged.cut.tracks.map(({ generations, ...t }) => generations
          ? { ...t, generations: generations.map(g => takes.get(g.id)!) } : t) }
        alignClips(cut)
        return cut
      }
    }
    if (keyed(old) && keyed(next) && keyed(live)) {
      const lists = [old, next, live].map(rows => new Map(rows.map(row => [row.id, row])))
      const [original, requested, current] = lists.map(rows => [...rows.keys()].filter(id => lists.every(list => list.has(id))))
      const reorder = !equal(original, requested) && !equal(requested, current)
      const reordered = !equal(original, current)
      if (reorder && reordered && !restoring) conflict(`${path} 顺序`, original, requested, current)
      const [prior, proposed, published] = lists
      const incoming = [...proposed.keys()], existing = [...published.keys()]
      const ids = reorder && !reordered ? weave(incoming, existing) : weave(existing, incoming)
      return ids.map(id => apply(`${path}[${id}]`, prior.get(id), proposed.get(id), published.get(id), path))
        .filter(row => row !== undefined)
    }
    // The submitted input and the provider receipt form one job; never splice their fields.
    if (collection !== 'jobs' && record(old) && record(next) && record(live)) {
      const fields = new Set([...Object.keys(live), ...Object.keys(next)])
      const values = []
      for (const field of fields) {
        const value = field === 'updatedAt' && collection && typeof next.updatedAt === 'number'
          && typeof live.updatedAt === 'number' && !restoring ? Math.max(next.updatedAt, live.updatedAt)
          : apply(path ? `${path}.${field}` : field, old[field], next[field], live[field])
        if (value !== undefined) values.push([field, value])
      }
      return Object.fromEntries(values)
    }
    if (!restoring) conflict(path, old, next, live)
    return live
  }
  return apply('', base, edited, latest) as CreationProject
}

async function readOptional<T>(file: string): Promise<T | undefined> {
  try { return JSON.parse(await readFile(file, 'utf8')) }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
  }
}

async function readProject(file: string): Promise<CreationProject> {
  if (!file.endsWith(PROJECT_EXT)) throw new Error(`请选择 ${PROJECT_EXT} 工程文件`)
  const project: CreationProject = JSON.parse(await readFile(file, 'utf8'))
  if (project?.version !== 1 || typeof project.id !== 'string' || !project.id || typeof project.name !== 'string' || !project.name.trim()
    || !Number.isSafeInteger(project.revision) || !Number.isFinite(project.updatedAt)
    || ![project.assets, project.types, project.entities, project.sequences, project.jobs].every(Array.isArray)) {
    throw new Error('工程文件格式或版本无效')
  }
  return project
}

/** The creation service serializes operations. Only the project file and its media travel with the work. */
export class CreationProjects {
  private readonly registry: string
  private readonly cursors = new Map<string, Cursor & { key: string }>()

  private readonly backupErrors = new Map<string, string>()

  async backup(open: OpenProject) {
    const { id } = open.entry
    try {
      await backupProject(open, revisionKey(open.project), this.backupLimit())
      this.backupErrors.delete(id)
    } catch (error) {
      this.backupErrors.set(id, '工程自动备份失败：' + String(error))
    }
  }

  backupError(id: string) { return this.backupErrors.get(id) }

  constructor(userData: string, private readonly backupLimit: () => number = () => DEFAULT_BACKUP_LIMIT) {
    this.registry = join(userData, 'creation', 'projects.json')
  }

  private indexFile(id: string) {
    return join(dirname(this.registry), 'disk', encodeURIComponent(id) + '.json')
  }

  private async index({ entry, project }: OpenProject, known?: DiskIndex, written?: DiskIndex) {
    const file = this.indexFile(entry.id)
    const old = await readOptional<DiskIndex>(file) ?? {}
    const index = await publishedIndex(dirname(entry.file), project, known ?? (written ? { ...old, ...written } : old))
    if (!equal(old, index)) await writeAtomicJson(file, index)
  }

  async syncDisk(open: OpenProject, guard: CreationGuard, dirty?: ReadonlySet<string>) {
    const previous = await readOptional<DiskIndex>(this.indexFile(open.entry.id)) ?? {}
    const draft = { entry: open.entry, project: structuredClone(open.project) }
    const result = await reconcileDisk(draft, previous, dirty)
    guard()
    if (result.retry) return { open, errors: ['素材仍在写入，稍后同步'], retry: true }
    const { index, errors, observed } = result
    if (!equal(draft.project, open.project)) open = await this.checkpoint(draft, observed, guard)
    await publishEntityFiles(dirname(open.entry.file), undefined, open.project, async () => {}, true, observed)
    await this.index(open, index)
    return { open, errors, retry: false }
  }

  async list(): Promise<ProjectEntry[]> {
    const entries = await readOptional<ProjectEntry[]>(this.registry)
    if (entries === undefined) return []
    if (!Array.isArray(entries) || !entries.every(entry => typeof entry?.id === 'string' && typeof entry.file === 'string'
      && typeof entry.name === 'string' && Number.isFinite(entry.openedAt))) {
      throw new Error('创作工程列表格式无效')
    }
    return entries
  }

  async unregister(entries: ProjectEntry[], ids: Set<string>) {
    await writeAtomicJson(this.registry, entries.filter(entry => !ids.has(entry.id)))
    for (const id of ids) this.cursors.delete(id)
  }

  async deleteProject(open: OpenProject) {
    const { id, file } = open.entry
    const entries = await this.list()
    const history = dirname(this.stepFile(id, ''))
    const prefix = encodeURIComponent(id) + '-'
    const steps = await readdir(history).catch(error => {
      if (error.code !== 'ENOENT') throw error
      return [] as string[]
    })
    await publishEntityFiles(dirname(file), open.project, undefined, () => removeProjectMedia(open))
    await unlink(file)
    await rm(this.indexFile(id), { force: true })
    await this.unregister(entries, new Set([id]))
    await rm(this.positionFile(id), { force: true })
    await rm(this.mediaDirectory(id), { recursive: true, force: true })
    for (const step of steps) {
      if (step.startsWith(prefix) && /^\d+-\d+\.json$/.test(step.slice(prefix.length))) await unlink(join(history, step))
    }
    await rmdir(dirname(file)).catch(() => {})
  }

  async forgetRecent(id: string): Promise<void> {
    const entries = await this.list()
    const index = entries.findIndex(item => item.id === id && item.openedAt > 0)
    if (index === -1) return
    const [entry] = entries.splice(index, 1)
    entries.push({ ...entry, openedAt: 0 })
    await writeAtomicJson(this.registry, entries)
  }

  async create(directory: string, name: string): Promise<OpenProject> {
    return this.createProject(directory, name)
  }

  async copy(id: string, directory: string, name: string): Promise<OpenProject> {
    const source = await this.open(id)
    return this.createProject(directory, name, { ...source, project: copyContents(source.project) })
  }

  private async createProject(directory: string, name: string, source?: OpenProject): Promise<OpenProject> {
    name = name.trim()
    if (!directory.trim() || !name || basename(name) !== name || name === '.' || name === '..') {
      throw new Error('请指定父目录和有效的工程名称')
    }
    const entries = await this.list()
    const root = resolve(directory, name)
    await mkdir(dirname(root), { recursive: true })
    await mkdir(root)
    if (source) {
      await cp(dirname(source.entry.file), root, {
        recursive: true, filter: path => path !== source.entry.file && path !== backupDirectory(source.entry.file)
      })
    }
    const file = join(root, source ? basename(source.entry.file) : `project${PROJECT_EXT}`)
    const project: CreationProject = {
      ...(source?.project ?? { assets: [], types: builtinTypes(), entityTags: [], entityFolders: true, entityMediaRead: true, entities: [], sequences: [], jobs: [], nodeCanvases: [defaultCanvas] }),
      version: 1, id: randomUUID(), name, revision: 1, updatedAt: Date.now()
    }
    await createDirectories(root, assetDirectories(project).values())
    await publishEntityFiles(root, undefined, project, () => writeAtomicJson(file, project, undefined, true))
    const open = await this.touch(entries, file, project)
    await this.index(open)
    return open
  }

  async register(file: string, expectedId?: string): Promise<OpenProject> {
    file = resolve(file)
    const project = await readProject(file)
    if (expectedId && project.id !== expectedId) throw new Error('请选择原工程的入口文件')
    await this.loadCursor(project)
    return this.touch(await this.list(), file, project)
  }

  private async touch(entries: ProjectEntry[], file: string, project: CreationProject): Promise<OpenProject> {
    const entry = { id: project.id, name: project.name, file, openedAt: Date.now() }
    await writeAtomicJson(this.registry, [entry, ...entries.filter(item => item.id !== entry.id && item.file !== file)])
    return { entry, project }
  }

  async open(id: string, touch = false): Promise<OpenProject> {
    const entries = await this.list()
    const entry = entries.find(item => item.id === id)
    if (!entry) throw new Error('请先导入创作工程')
    const open = await this.readEntry(entry)
    await this.loadCursor(open.project)
    return touch ? this.touch(entries, entry.file, open.project) : open
  }

  // Only a desktop open upgrades an existing project. Keep the original snapshot for history.
  async upgradeEntityFolders(open: OpenProject, guard: CreationGuard) {
    const { entry } = open
    const project = structuredClone(open.project)
    const root = dirname(entry.file)
    const directories = assetDirectories(project)
    await createDirectories(root, [...directories].filter(([id]) => id.startsWith('entity:') ||
      id.startsWith('type:') || id.startsWith('group:entity:')).map(([, path]) => path))
    return withCopies(root, async copy => {
      await ownEntityMedia({ entry, project }, project.entities, copy)
      if (project.folderFavorites && !project.folderFavorites.includes('entity:')) project.folderFavorites.push('entity:')
      project.entityFolders = true
      delete project.entityTags
      migrateEntityTypes(project)
      guard()
      return this.checkpoint({ entry, project })
    })
  }

  async readEntry(entry: ProjectEntry): Promise<OpenProject> {
    const project = await readProject(entry.file)
    if (project.id !== entry.id) throw new Error('工程已更换，请重新定位')
    return { entry: { ...entry, name: project.name }, project }
  }

  history(id: string) {
    const cursor = this.cursors.get(id)
    return { canUndo: !!cursor?.undo, canRedo: !!cursor?.redo, lastEdit: cursor?.lastEdit }
  }

  // Follow each active stack from its head; checkpoints and discarded branches are not edits.
  async editHistory({ project }: OpenProject, args: Record<string, unknown>) {
    const cached = this.cursors.get(project.id)
    const head = revisionKey(project)
    const cursor = cached?.key === head ? cached : await readOptional<Step>(this.stepFile(project.id, head))
    const offset = typeof args.offset === 'number' ? Math.max(0, Math.floor(args.offset)) : 0
    const limit = typeof args.limit === 'number' ? Math.max(1, Math.floor(args.limit)) : 20
    const items: (EditInfo & { direction: Direction })[] = []
    let index = 0
    for (const direction of ['undo', 'redo'] as const) {
      if (args.direction && args.direction !== direction) continue
      let key = cursor?.[direction]
      while (key) {
        const step = await readOptional<Step>(this.stepFile(project.id, key))
        if (!step) break
        const info = stepInfo(step, key)
        key = step.next
        if (!info || index++ < offset) continue
        if (items.length === limit) return { offset, items, nextOffset: offset + limit }
        const { origin, action, revision, updatedAt } = info
        items.push({ direction, origin, action, revision, updatedAt })
      }
    }
    return { offset, items, nextOffset: null }
  }

  private positionFile(id: string): string {
    return join(dirname(this.registry), 'positions', `${encodeURIComponent(id)}.json`)
  }

  private async readPosition(projectId: string): Promise<VideoPosition> {
    return await readOptional<VideoPosition>(this.positionFile(projectId)) ?? { projectId, last: '', sequences: {} }
  }

  async position(project: CreationProject): Promise<VideoPosition> {
    return positionView(project, await this.readPosition(project.id))
  }

  // Window preferences stay outside the portable project and its undo/redo lineage.
  async savePosition(project: CreationProject, value: unknown, guard?: CreationGuard): Promise<VideoPosition> {
    const saved = await this.readPosition(project.id)
    const sequence = record(value) && project.sequences.find(item => item.id === value.sequenceId)
    if (sequence) {
      saved.last = sequence.id
      saved.sequences[sequence.id] = onTimeline(sequence, value as Position)
      await writeAtomicJson(this.positionFile(project.id), saved, guard)
    }
    return positionView(project, saved)
  }

  private stepFile(id: string, key: string): string {
    return join(dirname(this.registry), 'history', `${encodeURIComponent(id)}-${key}.json`)
  }

  private mediaDirectory(id: string) {
    return join(dirname(this.registry), 'history', encodeURIComponent(id) + '.media')
  }

  async replaceMedia(current: OpenProject, args: Record<string, unknown>, origin: string, guard: CreationGuard): Promise<OpenProject> {
    guard()
    return withReplacement(current, args, (draft, replacedId) => this.commit(current, draft, {
      origin, before: current.project, replacedId, next: this.cursors.get(current.entry.id)!.undo
    }, 'edit', guard))
  }

  async deleteMedia(current: OpenProject, ids: unknown, origin: string, guard: CreationGuard) {
    const { entry, project: before } = current
    const draft = structuredClone(before)
    const directory = this.mediaDirectory(entry.id)
    await mkdir(directory, { recursive: true })
    await this.backup(current)
    const media: StoredMedia[] = []
    return withFileMoves(async move => {
      const notice = await deleteAssets({ entry, project: draft }, ids, async (file, path) => {
        const key = randomUUID()
        await move(file, join(directory, key))
        media.push({ path, key })
      })
      const open = await this.commit(current, draft, { origin, before, media, next: this.cursors.get(entry.id)!.undo }, 'edit', guard)
      return { open, notice }
    })
  }

  private async loadCursor(project: CreationProject): Promise<void> {
    const key = revisionKey(project)
    if (this.cursors.get(project.id)?.key === key) return
    const step = await readOptional<Step>(this.stepFile(project.id, key))
    const lastEdit = step && stepInfo(step, key)
    this.cursors.set(project.id, { key, undo: step?.undo, redo: step?.redo, lastEdit })
  }

  // Follow the published lineage only. Each step already stores its predecessor,
  // including revisions written by earlier versions of the editor.
  private async snapshot(project: CreationProject, revision: number): Promise<CreationProject> {
    while (project.revision > revision) {
      const step = await readOptional<Step>(this.stepFile(project.id, revisionKey(project)))
      if (!step) break
      project = step.before
    }
    if (project.revision !== revision) throw new Error('工程版本已更新，请重新打开')
    return project
  }

  private async current(id: string, revision: number): Promise<OpenProject> {
    const current = await this.open(id)
    if (current.project.revision !== revision) throw new Error('工程版本已更新，请重新打开')
    return current
  }

  /** Publish a generation receipt without pushing, popping or clearing either editing stack. */
  async checkpoint(open: OpenProject, observed?: Map<string, EntityFile>, guard?: CreationGuard): Promise<OpenProject> {
    const current = await this.current(open.entry.id, open.project.revision)
    const { undo, redo, lastEdit } = this.cursors.get(open.entry.id)!
    return this.commit(current, structuredClone(open.project), { before: current.project, undo, redo, lastEdit }, undefined, guard, observed)
  }

  /** Only local edits opt into rebasing. Apply once to the exact revision the caller saw. */
  async edit(id: string, revision: number, origin: string, apply: (draft: CreationProject, moves: AssetRename[], texts: TextWrite[]) => void | Promise<void>,
    guard?: CreationGuard, merge = false): Promise<OpenProject> {
    const current = merge === true ? await this.open(id) : await this.current(id, revision)
    const base = await this.snapshot(current.project, revision)
    const draft = structuredClone(base)
    guard?.()
    const moves: AssetRename[] = []
    const texts: TextWrite[] = []
    await apply(draft, moves, texts)
    let project = draft
    if (base !== current.project) {
      project = rebase(base, draft, current.project)
      for (const sequence of project.sequences) {
        const previous = current.project.sequences.find(s => s.id === sequence.id)
        if (previous && previous !== sequence) checkTrackLocks(previous, sequence)
      }
    }
    return this.commit(current, project, { origin, before: current.project, next: this.cursors.get(id)!.undo,
      ...(moves.length && { moves }), ...(texts.length && { texts }) }, 'edit', guard)
  }

  async undo(id: string, revision: number, guard?: CreationGuard): Promise<OpenProject> {
    return this.restore(id, revision, 'undo', guard)
  }

  async redo(id: string, revision: number, guard?: CreationGuard): Promise<OpenProject> {
    return this.restore(id, revision, 'redo', guard)
  }

  private async restore(id: string, revision: number, direction: Direction, guard?: CreationGuard): Promise<OpenProject> {
    const current = await this.current(id, revision)
    const cursor = this.cursors.get(id)!
    const key = cursor[direction]
    if (!key) throw new Error(direction === 'undo' ? '没有可撤销的编辑' : '没有可重做的编辑')
    const step: Step = JSON.parse(await readFile(this.stepFile(id, key), 'utf8'))
    const inverse = direction === 'undo' ? 'redo' : 'undo'
    const after = await this.snapshot(current.project, step.before.revision + 1)
    const project = rebase(after, step.before, current.project, true)
    // Only this step's saved originals can revive a deleted asset.
    const currentIds = new Set(current.project.assets.map(a => a.id))
    const textPaths = new Set(step.texts?.map(t => t.path))
    const stored = new Set(step.media?.map(item => item.path))
    if (current.project.deletedAssets?.length) {
      const deleted = new Set(current.project.deletedAssets.map(a => a.id))
      project.assets = project.assets.filter(a => !deleted.has(a.id) || stored.has(a.path) || currentIds.has(a.id))
    }
    // Relinks keep their previous path; new imports move out of the scanned tree.
    const live = new Set(project.assets.map(a => a.path))
    // A checkpoint can pin an import after the edit. Keep its file in place for
    // the submitted job; disk sync already claims those paths outside the library.
    const pinned = new Set(project.jobs.flatMap(job => job.references?.map(ref => ref.path) ?? []))
    const retired = new Set(current.project.retiredEntityPaths)
    const remaining = new Set(project.assets.map(a => a.id))
    // An import moved into its final directory in the same edit has no prior
    // library path. Its final file belongs to history or a frozen input below.
    const moves = step.moves?.reverse().filter(m => currentIds.has(m.id) && remaining.has(m.id))
      .map(({ id, from, to }) => ({ id, from: to, to: from }))
    const movedPaths = new Set(moves?.map(move => move.from))
    const media = new Map<string, StoredMedia>()
    for (const a of current.project.assets) {
      if (live.has(a.path) || pinned.has(a.path) || movedPaths.has(a.path)) continue
      if (a.id === step.replacedId) continue
      if (remaining.has(a.id)) retired.add(a.path)
      else if (a.path.startsWith('assets/') && !textPaths.has(a.path)) {
        media.set(a.path, { path: a.path, key: randomUUID() })
      }
    }
    for (const path of live) retired.delete(path)
    if (retired.size) project.retiredEntityPaths = [...retired]
    else delete project.retiredEntityPaths
    const texts = step.texts?.map(item => ({ ...item, before: item.after, after: item.before }))
      .filter(item => item.after === null || remaining.has(item.id))
    return this.commit(current, project, {
      origin: step.origin, before: current.project, next: cursor[inverse], [direction]: step.next, moves, replacedId: step.replacedId,
      ...(texts?.length && { texts }), ...(media.size && { media: [...media.values()] })
    }, direction, guard, undefined, step.media?.filter(item => live.has(item.path)))
  }

  private async commit(current: OpenProject, draft: CreationProject, step: Step, action?: EditInfo['action'], guard?: CreationGuard,
    observed?: Map<string, EntityFile>, restore: StoredMedia[] = []): Promise<OpenProject> {
    const { entry, project: before } = current
    const name = draft.name.trim()
    if (!name) throw new Error('请输入工程名称')
    const project = { ...draft, name, id: entry.id, revision: before.revision + 1, updatedAt: Date.now(),
      assets: draft.assets.map(a => ({ ...a })), jobs: draft.jobs.map(job => job.references
        ? { ...job, references: job.references.map(ref => ({ ...ref })) } : job) }
    reconcileFolders(project)
    reconcileLibrary(project)
    const key = revisionKey(project)
    if (action) {
      step[action === 'undo' ? 'redo' : 'undo'] = key
      step.lastEdit = { origin: step.origin!, action, revision: project.revision, updatedAt: project.updatedAt }
    }
    // Write the inverse first. Only the published project's revision selects the active history.
    const moves = step.moves ?? []
    if ((action === 'undo' || action === 'redo') && moves.length) restoreJobPaths(before, project, moves)
    const texts = step.texts ?? []
    const written: DiskIndex | undefined = texts.length ? {} : undefined
    // Explicit deletion already captured the originals before moving them into history.
    if (action !== 'edit' || !step.media) await this.backup(current)
    // A legacy original can live outside its logical directory. Restore the saved
    // path verbatim; a second directory move would compete with redo's retirement.
    const restoredPaths = new Set(restore.map(item => item.path))
    const tree = (action === 'undo' || action === 'redo') && (restoredPaths.size || step.replacedId)
      ? { ...project, assets: project.assets.filter(a => a.id !== step.replacedId && !restoredPaths.has(a.path)) }
      : project
    await syncAssetTree(current, tree, moves, async () => {
      if (moves.length) step.moves = moves
      if (texts.length) step.texts = texts
      if (step.replacedId) {
        const path = replacedPath(before, project, step.replacedId)
        if (path) (step.media ??= []).push({ path, key: randomUUID() })
      }
      await writeAtomicJson(this.stepFile(entry.id, key), step, guard)
      const publish = () => withAssetRenames(entry, moves, () => withTextWrites(entry, texts, written, () =>
        publishEntityFiles(dirname(entry.file), before, project,
          () => writeAtomicJson(entry.file, project, guard), false, observed)))
      const retire = action === 'edit' && !step.replacedId ? [] : step.media ?? []
      if (!restore.length && !retire.length) return publish()
      const directory = this.mediaDirectory(entry.id)
      await mkdir(directory, { recursive: true })
      const root = await assetRoot(entry, [...restore, ...retire].map(item => item.path))
      await withFileMoves(async move => {
        for (const { path, key } of retire) await move(join(root, path), join(directory, key))
        for (const { path, key } of restore) await move(join(directory, key), join(root, path))
        await publish()
      })
    })
    this.cursors.set(entry.id, { key, undo: step.undo, redo: step.redo, lastEdit: step.lastEdit })
    if (project.name !== entry.name) {
      entry.name = project.name
      const entries = await this.list()
      await writeAtomicJson(this.registry, entries.map(item => item.id === entry.id ? entry : item))
    }
    // A cache failure after publication must not roll back successfully copied originals.
    if (!observed) await this.index({ entry, project }, undefined, written).catch(error => console.warn('[oneiron] 素材路径索引更新失败', error))
    return { entry, project }
  }
}
