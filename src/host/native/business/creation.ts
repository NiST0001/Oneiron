import { readFileSync, watch as watchPath, type FSWatcher } from 'node:fs'
import { basename, dirname, join, sep } from 'node:path'
import { CreationQueue } from './creation-queue'
import { writeAtomicJson } from '../../../main/atomic-json-file'
import type { ScheduleExport } from '../../../main/creation/render/delivery'
import type { CreationWorkspace } from '../../../main/creation/workspace'
import { CREATION_SHARED_OPERATIONS, CREATION_TOOL_OPERATIONS } from '../../../shared/capabilities'
import { DEFAULT_BACKUP_LIMIT, creationInstalled, type CreationActor, type CreationCommand, type CreationGuard, type CreationSettings, type GenerationJob, type ProjectEntry } from '../../../shared/creation'
import { createCreationUi } from './creation-ui'
import { nativeBusinessLane } from './registry'
import type { NativeBusinessDomain } from './types'

type Source = { cwd: string; sessionPath?: string; sessionId?: string }
interface Options {
  userData: string
  people(): Promise<CreationActor[]>
  actor(source: Source): CreationActor
  changed(): void
  committed?(change: import('../../../shared/desktop-protocol/agent').CreationProjectChange): void
  progress?(value: import('../../../shared/desktop-protocol/agent').CreationRenderProgress): void
}

// The SDK factory asks for this bit synchronously. Starting the shell only reads the
// preference; the project registry and all media code stay behind the dynamic import.
function preferences(path: string): CreationSettings {
  const defaults = { installed: creationInstalled, enabled: creationInstalled, recentLimit: 8, backupLimit: DEFAULT_BACKUP_LIMIT }
  if (!creationInstalled) return defaults
  try {
    const { enabled, recentLimit, backupLimit = DEFAULT_BACKUP_LIMIT } = JSON.parse(readFileSync(path, 'utf8'))
    if (typeof enabled !== 'boolean' || !Number.isSafeInteger(recentLimit) || recentLimit < 0
      || !Number.isSafeInteger(backupLimit) || backupLimit < 0) throw new Error('创作偏好格式错误')
    return { installed: true, enabled, recentLimit, backupLimit }
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return defaults
    throw error
  }
}

export function createCreationDomain(options: Options): NativeBusinessDomain & {
  enabled(): boolean
  windowClosed(): void
  call(source: Source, command: CreationCommand): Promise<unknown>
} {
  const file = join(options.userData, 'creation', 'settings.json')
  let workspace: CreationWorkspace | undefined
  let retired = false
  const queue = new CreationQueue()
  const ui = createCreationUi(() => retired ? undefined : options.committed)
  const timers = new Map<string, ReturnType<typeof setTimeout>>()
  const collecting = new Set<Promise<void>>()
  let library: { entry: ProjectEntry; revision: number; retry(): void; close(): void } | undefined
  function watchLibrary(entry: ProjectEntry, revision: number) {
    // Headless consumers without a revision channel reconcile on explicit open.
    if (retired || !options.committed || library?.entry.file === entry.file && library.entry.id === entry.id) return
    library?.close()
    const root = dirname(entry.file)
    const handles: FSWatcher[] = []
    let timer: ReturnType<typeof setTimeout> | undefined
    let pending: Set<string> | undefined = new Set()
    let queued = false, watchNotice = '', lastNotice = ''
    const current = { entry, revision, retry: () => schedule(), close() {
      library = undefined
      clearTimeout(timer)
      detach()
    } }
    library = current
    function detach() {
      for (const handle of handles.splice(0)) handle.close()
    }
    function publish(revision?: number, error?: string) {
      if (library !== current) return
      const notice = [watchNotice, error].filter(Boolean).join('\n')
      const changed = notice !== lastNotice
      if (!changed && (revision === undefined || revision === current.revision)) return
      current.revision = revision ?? current.revision
      lastNotice = notice
      // An explicit empty notice clears a recovered error even without a new revision.
      options.committed?.({ projectId: entry.id, revision: current.revision, ...(changed || notice ? { notice } : {}) })
    }
    async function sync() {
      queued = false
      if (library !== current || !enabled() || !workspace) return
      // Drain at the queue head. Changes during this scan get a fresh batch.
      const dirty = pending
      pending = new Set()
      if (handles.length < 2) attach()
      try {
        const result = await workspace.syncDisk(entry.id, active, dirty)
        if (result?.retry) schedule(dirty)
        publish(result?.revision, result?.notice)
      } catch (error) {
        pending = undefined
        publish(undefined, '素材同步失败：' + String(error))
      }
    }
    function schedule(paths?: Iterable<string>, delay = 300) {
      if (library !== current) return
      // An unnamed event or a gap in coverage supersedes all path hints.
      if (!paths) pending = undefined
      else if (pending) for (const path of paths) pending.add(path)
      if (queued) return
      clearTimeout(timer)
      timer = setTimeout(() => {
        queued = true
        void queue.write(sync).catch(() => {})
      }, delay)
      timer.unref()
    }
    function listen(path: string, recursive: boolean) {
      const handle = watchPath(path, { recursive, persistent: false }, (event, name) => {
        if (!handles.includes(handle)) return
        if (recursive) schedule(name ? ['assets/' + name.split(sep).join('/')] : undefined)
        // Windows also reports descendant writes as a change on the parent directory.
        else if (!name || (name === 'assets' && (event === 'rename' || process.platform !== 'win32')) || name === basename(root)) reconnect()
      })
      function reconnect(error?: Error) {
        if (!handles.includes(handle)) return
        detach()
        if (error) {
          watchNotice = '素材监听中断：' + error.message
          publish()
        }
        schedule()
      }
      handles.push(handle)
      handle.on('error', reconnect)
      handle.on('close', reconnect)
    }
    function attach() {
      try {
        // Keep the parent if assets is absent, so recreation wakes us immediately.
        if (!handles.length) listen(root, false)
        listen(join(root, 'assets'), true)
        watchNotice = ''
      } catch (error) {
        watchNotice = '素材监听失败，暂时改为定时同步：' + String(error)
        schedule(undefined, 5000)
      }
    }
    attach()
    if (watchNotice) publish()
    return watchNotice
  }
  function stopWatching() {
    ui.windowClosed()
    library?.close()
    for (const timer of timers.values()) clearTimeout(timer)
    timers.clear()
  }
  function watch(entry: ProjectEntry, job: GenerationJob) {
    const owner = workspace
    if (!owner || retired || job.status !== 'submitted' || job.error) return
    const remote = job.remote
    const provider = job.input.provider
    if (provider === 'dreamina' || provider === 'local' || provider === 'elevenlabs' || provider === 'elevenlabs-cli') return
    if (provider === 'jimeng-novel' ? !remote?.threadId || !remote.runId : !remote?.taskId) return
    const key = JSON.stringify([entry.id, job.id])
    if (timers.has(key)) return
    const guard = () => {
      active()
      if (workspace !== owner || timers.get(key) !== timer) throw new Error('创作已关闭')
    }
    const poll = async () => {
      if (!enabled() || workspace !== owner) return
      const commit = await owner.collect(entry, job, guard)
      if (!commit || retired || workspace !== owner) return
      const result = await queue.write(commit)
      if (result?.revision) {
        if (library?.entry.id === entry.id) library.revision = result.revision
        const { id, status, remote, error } = result.job
        options.committed?.({ projectId: entry.id, revision: result.revision,
          job: { id, running: status === 'submitted' && !error, progress: remote?.progress } })
      }
      return result?.job
    }
    const timer = setTimeout(() => {
      const done = poll().then(next => {
        if (timers.get(key) !== timer) return
        timers.delete(key)
        if (next) watch(entry, next)
      }, () => {
        if (timers.get(key) === timer) timers.delete(key)
      })
      collecting.add(done)
      void done.then(() => collecting.delete(done))
    }, 5000)
    timers.set(key, timer)
  }
  // Other windows have their own Node host. Observe the profile's atomic publication
  // both at SDK registration and when an admitted command reaches the queue head.
  function readSettings() {
    const settings = preferences(file)
    if (!settings.enabled) { stopWatching(); workspace = undefined }
    return settings
  }
  function enabled() {
    try { return !retired && readSettings().enabled }
    catch { return false } // The settings page reports the underlying read error.
  }
  const active = () => { if (retired) throw new Error('创作连接已关闭') }
  const tools: readonly string[] = CREATION_TOOL_OPERATIONS
  // The window and the agent have separate entry points, even for shared commands.
  const operations = ['settings', 'configure', 'people', 'grants.set', 'create', 'import', 'copy', 'unpack', 'relocate', 'ui.reply',
    'forgetRecent', 'deletePreview', 'deleteProject', 'entities.display', 'folders.deletePreview', 'folders.delete',
    'text.read', 'generate.confirm', 'generate.cancel', 'preview', 'hover', 'project.history', 'playback', 'playback.live', 'recording.take', 'save',
    ...CREATION_SHARED_OPERATIONS]

  async function execute({ op, args }: CreationCommand, guard: CreationGuard, actor?: CreationActor, ticket?: number, schedule?: ScheduleExport) {
    guard()
    const settings = readSettings()
    if (op === 'settings') return { settings }
    if (op === 'configure' && creationInstalled) {
      const next = { enabled: args.enabled ?? settings.enabled, recentLimit: args.recentLimit ?? settings.recentLimit,
        backupLimit: args.backupLimit ?? settings.backupLimit }
      if (typeof next.enabled !== 'boolean' || typeof next.recentLimit !== 'number'
        || !Number.isSafeInteger(next.recentLimit) || next.recentLimit < 0) throw new Error('最近工程数量请填写非负整数')
      if (typeof next.backupLimit !== 'number' || !Number.isSafeInteger(next.backupLimit) || next.backupLimit < 0) {
        throw new Error('最大备份份数请填写非负整数')
      }
      await writeAtomicJson(file, next, guard)
      const changed = settings.enabled !== next.enabled
      if (!next.enabled) { stopWatching(); workspace = undefined }
      if (changed) options.changed()
      return { settings: { installed: true, ...next } }
    }
    if ((typeof __ONEIRON_CREATION__ === 'undefined' || __ONEIRON_CREATION__) && settings.enabled) {
      if (op === 'people') return { people: await options.people() }
      if (!workspace) {
        const { CreationWorkspace } = await import('../../../main/creation/workspace')
        guard()
        workspace ??= new CreationWorkspace(options.userData, watch, () => preferences(file).backupLimit)
      }
      const result = await workspace.run({ op, args }, guard, actor, !actor && ticket !== undefined && options.progress
        ? (frame, total) => { if (!retired) options.progress?.({ ticket, frame, total }) } : undefined, schedule)
      if (schedule) return result
      if ('deletedProject' in result || 'removedProjects' in result) {
        const removed = new Set('removedProjects' in result ? result.removedProjects : [])
        if ('deletedProject' in result) removed.add(result.deletedProject)
        if (library && removed.has(library.entry.id)) library.close()
        for (const [key, timer] of timers) {
          if (!removed.has(JSON.parse(key)[0])) continue
          clearTimeout(timer)
          timers.delete(key)
        }
      }
      if ('project' in result) {
        if (!actor && 'entry' in result && result.entry && ['create', 'open', 'import', 'relocate', 'copy', 'unpack'].includes(op)) {
          const notice = watchLibrary(result.entry, result.project.revision)
          if (result.retryDisk) library?.retry()
          if (notice) result.notice = [result.notice, notice].filter(Boolean).join('\n')
        }
        if (library?.entry.id === result.project.id) library.revision = result.project.revision
      }
      if (!actor && 'project' in result && 'entry' in result && result.entry && (op === 'open' || op === 'relocate'
        || op === 'generate.confirm' || op === 'generate.status')) {
        for (const job of result.project.jobs) watch(result.entry, job)
      }
      if (actor && op === 'nodes.switch' && 'canvasId' in result) {
        options.committed?.({ projectId: result.project.id, revision: result.project.revision, canvasId: result.canvasId })
      } else if (actor && op !== 'open' && 'project' in result && (op === 'transfer' || result.project.revision !== args.revision)) {
        options.committed?.({ projectId: result.project.id, revision: result.project.revision })
      }
      return result
    }
    throw new Error(creationInstalled ? '创作已关闭' : '请先安装创作组件')
  }

  // The editors read immutable snapshots. A slow account catalog must
  // not queue playback or saves behind it. Settings changes still drain all reads.
  function enqueue(command: CreationCommand, guard: CreationGuard, actor?: CreationActor, ticket?: number) {
    active()
    const operation = queue.enqueue(command.op, !!actor, schedule => execute(command, guard, actor, ticket, schedule))
    return operation.catch(error => ({
      error: error instanceof Error ? error.message : '创作操作失败',
      ...(!actor && error?.staleProject ? { staleProject: error.staleProject } : {})
    }))
  }
  return {
    domain: 'creation', operations, enabled, windowClosed: ui.windowClosed,
    captureLane(op, args) {
      const lane = nativeBusinessLane('creation', op, null)
      if (op === 'ui.reply') return ui.replyLane(lane, args as CreationCommand['args'])
      return lane === 'creation' ? 'creation:edit' : lane
    },
    execute(op, args, context) {
      if (op === 'ui.reply') return ui.reply(args as CreationCommand['args'])
      return enqueue({ op, args: args as CreationCommand['args'] }, context.assertCurrent, undefined, context.intentRevision)
    },
    async call(source, command) {
      if (!enabled() || !tools.includes(command.op)) throw new Error('请在创作窗口操作')
      const result = await enqueue(command, active, options.actor(source))
      // Wait outside the workspace queue so the editor can finish its own work and reply.
      return 'ui' in result && result.ui ? ui.request(result) : result
    },
    retire() { retired = true; stopWatching() },
    async shutdown() { retired = true; stopWatching(); await Promise.all([queue.drain(), ...collecting]); workspace = undefined }
  }
}
