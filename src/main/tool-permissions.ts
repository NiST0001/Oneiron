import { closeSync, constants, existsSync, fstatSync, lstatSync, openSync, readSync, realpathSync } from 'node:fs'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { createHash, randomUUID } from 'node:crypto'
import { basename, dirname, join, resolve, sep } from 'node:path'
import { settleJsonQueue, writeAtomicJson } from './atomic-json-file'
import type {
  ProjectToolPermissionPolicy,
  ToolPermissionCategory,
  ToolPermissionDecision,
  ToolPermissionRules
} from '../shared/types'

import { CREATION_LIBRARY_QUERIES } from '../shared/capabilities'
import { TOOL_PERMISSION_CATEGORIES as CATEGORIES } from '../shared/types'
import { channelNames } from '../shared/desktop-protocol/bot-channels'
import type { NativeP4PolicySnapshot } from '../shared/desktop-protocol/native-p4-capabilities'

export const TOOL_PERMISSION_MARKER = '__ONEIRON_TOOL_PERMISSION__:'
/** Marker for the silent checkpoint gate: the extension asks the main process
    to create the run checkpoint before the first write-capable tool runs. */
export const RUN_CHECKPOINT_MARKER = '__ONEIRON_RUN_CHECKPOINT__'

export const DEFAULT_TOOL_PERMISSION_RULES: ToolPermissionRules = {
  read: 'allow',
  write: 'allow',
  shell: 'allow',
  network: 'ask',
  external: 'ask'
}

interface ToolPermissionFile {
  version: 1
  projects: Record<string, ToolPermissionRules>
}

// Bind the same operation list in the application and the standalone extension.
const creationReads = [
  ...CREATION_LIBRARY_QUERIES, 'generate.preview', 'clip.thumbnails', 'ui.selection', 'home', 'open', 'providers', 'proxies.list',
  'assets.duplicates', 'assets.similar', 'assets.compare', 'frames.analyze', 'mix.analyze', 'video.inspect', 'compare'
]
export const permissionExecutionCategories = executionCategories.bind(null, creationReads)

function executionCategories(reads: readonly string[], toolName: string, value: unknown, _cwd: string, toolInfo?: { sourceInfo?: { source?: string } }): ToolPermissionCategory[] {
  const input = value && typeof value === 'object' ? value as Record<string, unknown> : {}
  const native = toolInfo?.sourceInfo?.source === 'builtin'
  if (toolName === 'oneiron_task' || toolName === 'oneiron_ask_user' || toolName === 'oneiron_subagents') return []
  if (toolName === 'codemode' || toolName === 'mcp' || toolName === 'mcpScript' || toolName.startsWith('mcp__')) return ['read', 'write', 'shell', 'network', 'external']
  if (native && ['list_mcp_resources', 'list_mcp_resource_templates', 'read_mcp_resource'].includes(toolName)) return ['network', 'read', 'external']
  if (native && toolName === 'tool_search') return ['read', 'external']
  // Explicit replacement of a builtin name carries no builtin side-effect guarantee.
  if (toolInfo?.sourceInfo?.source && !native && ['read', 'grep', 'find', 'ls', 'write', 'edit', 'bash', 'powershell'].includes(toolName)) {
    return ['read', 'write', 'shell', 'network', 'external']
  }
  if (toolName === 'oneiron_avatar') return input.operation === 'remove' ? ['write', 'external'] : ['read', 'write', 'external']
  if (toolName === 'oneiron_relationship') return input.operation === 'update' ? ['write'] : ['read']
  if (toolName === 'oneiron_channel_read') return ['read']
  if (toolName === 'oneiron_channel_connection') return input.operation === 'list' ? ['read']
    : input.operation === 'connect' ? ['network', 'write', 'external'] : ['write', 'external']
  if (toolName === 'oneiron_channel_manage') {
    const operation = String(input.operation)
    if (['accounts', 'notifications', 'help'].includes(operation)) return ['read', 'external']
    return /^(?:_?get_|nc_get_)/.test(operation) ? ['network', 'read', 'external'] : ['network', 'write', 'read', 'external']
  }
  if (toolName === 'oneiron_channel_chat') {
    if (['history', 'message', 'friends', 'groups', 'members', 'member', 'profile', 'reactions'].includes(String(input.operation))) return ['network', 'read', 'external']
    return ['network', 'write', 'read', 'external']
  }
  if (toolName === 'oneiron_reply_image') {
    if (input.operation === 'list') return ['read', 'external']
    if (['view', 'stickerList', 'stickerDetails', 'stickerView'].includes(String(input.operation))) return ['network', 'read', 'external']
    if (input.operation === 'forget') return ['write', 'read', 'external']
    return ['network', 'write', 'read', 'external']
  }
  if (toolName === 'oneiron_block_sender') return ['write']
  if (toolName === 'oneiron_outreach') {
    if (input.operation === 'accounts') return ['read']
    if (input.operation !== 'send') return ['network', 'read', 'external']
    return input.file ? ['network', 'write', 'read', 'external'] : ['network', 'write', 'external']
  }
  if (toolName === 'oneiron_group') {
    if (input.operation !== 'send') return ['read', 'external']
    return Array.isArray(input.images) && input.images.length ? ['write', 'read', 'external'] : ['write', 'external']
  }
  if (toolName === 'oneiron_speech') {
    const categories: ToolPermissionCategory[] = ['read', 'external']
    if (input.op === 'synthesize' || input.op === 'subtitles') categories.unshift('write')
    if (input.remote === true) categories.unshift('network')
    return categories
  }
  if (toolName === 'oneiron_creation') {
    const args = input.args as Record<string, unknown> | undefined
    if (reads.includes(input.op as string)
      || (input.op === 'assets.batchRename' || input.op === 'assets.autoTag') && args?.preview === true
      || input.op === 'nodes.template' && args?.action === 'export'
      || ['assets.delete', 'history.delete', 'sequences.remove'].includes(String(input.op)) && (args?.confirmed !== true || args.preview === true)) return ['read', 'external']
    if ((input.op === 'captions.transcribe' || input.op === 'captions.synthesize') && (input.args as { remote?: boolean })?.remote === true) return ['network', 'write', 'read', 'external']
    if (input.op === 'providers.models') return ['network', 'read', 'external']
    if (input.op === 'nodes.run' || input.op === 'generate.status' || input.op === 'generate.submit') return ['network', 'read', 'write', 'external']
    return ['write', 'read', 'external']
  }
  if (['read', 'grep', 'find', 'ls'].includes(toolName)) return ['read']
  if (['write', 'edit'].includes(toolName)) return ['write']
  if (['bash', 'powershell'].includes(toolName)) {
    const command = typeof input.command === 'string' ? input.command : ''
    return /(^|[;&|\s])(curl|wget|ssh|scp|sftp|rsync|telnet|nc|ncat|ftp|gh\s+api|git\s+(clone|fetch|pull|push)|npm\s+(install|publish|view)|pnpm\s+(add|install)|yarn\s+(add|install)|pip\s+install|cargo\s+install|docker\s+pull|kubectl\s+)/i.test(command) ? ['shell', 'network'] : ['shell']
  }
  return /(web|http|fetch|browser|search|crawl|url|download|upload|request|api)/i.test(toolName) ? ['network'] : ['external']
}

/** Shared with the standalone gate, including normalization of saved keys. */
function canonicalPolicyCwd(cwd: string, io: Pick<typeof import('node:fs'), 'realpathSync'> & Pick<typeof import('node:path'), 'resolve'>): string {
  const absolute = io.resolve(cwd)
  try {
    return io.realpathSync.native(absolute)
  } catch {
    return absolute
  }
}

function canonicalCwd(cwd: string): string {
  return canonicalPolicyCwd(cwd, { resolve, realpathSync })
}

/** Serialized into the standalone gate: all filesystem/path dependencies are explicit. */
function worktreePolicyRoot(
  canonicalPath: string,
  io: Pick<typeof import('node:fs'), 'closeSync' | 'constants' | 'existsSync' | 'fstatSync' | 'lstatSync' | 'openSync' | 'readSync' | 'realpathSync'>
    & Pick<typeof import('node:path'), 'basename' | 'dirname' | 'resolve' | 'sep'>
): string {
  const marker = io.sep + '.oneiron-worktrees' + io.sep
  const index = canonicalPath.indexOf(marker)
  if (index < 0) return canonicalPath
  const prefix = canonicalPath.slice(0, index) || io.sep
  // Keep the in-project layout tied to the repository, not a branch-named child.
  if (io.existsSync(io.resolve(prefix, '.git'))) return prefix
  const parts = canonicalPath.slice(index + marker.length).split(io.sep)
  if (!parts[0]) return canonicalPath
  const worktree = io.resolve(prefix, '.oneiron-worktrees', parts[0])
  const gitfile = io.resolve(worktree, '.git')
  let hasGitfile = false
  try {
    io.lstatSync(gitfile)
    hasGitfile = true
    const directory = (path: string): string => {
      if (!io.lstatSync(path).isDirectory()) throw new Error('Invalid worktree directory')
      return io.realpathSync.native(path)
    }
    const readMetadata = (path: string): string => {
      const before = io.lstatSync(path)
      if (!before.isFile() || before.size < 1) throw new Error('Invalid worktree metadata')
      const fd = io.openSync(path, io.constants.O_RDONLY | (io.constants.O_NOFOLLOW ?? 0) | (io.constants.O_NONBLOCK ?? 0))
      try {
        const same = (stat: typeof before): boolean => stat.isFile() && stat.dev === before.dev && stat.ino === before.ino
          && stat.size === before.size && stat.mtimeMs === before.mtimeMs && stat.ctimeMs === before.ctimeMs
        if (!same(io.fstatSync(fd))) throw new Error('Changed worktree metadata')
        const buffer = Buffer.alloc(before.size)
        const length = io.readSync(fd, buffer, 0, buffer.length, 0)
        if (length !== before.size || !same(io.fstatSync(fd)) || !same(io.lstatSync(path))) throw new Error('Changed worktree metadata')
        const text = buffer.toString('utf8', 0, length)
        const line = text.replace(/\r?\n$/, '')
        if (!line || /[\0\r\n]/.test(line) || !buffer.subarray(0, length).equals(Buffer.from(text))) throw new Error('Invalid worktree metadata')
        return line
      } finally {
        io.closeSync(fd)
      }
    }
    if (directory(worktree) !== worktree) return canonicalPath
    const pointer = readMetadata(gitfile)
    if (!pointer.startsWith('gitdir: ') || pointer.length <= 8) return canonicalPath
    const entry = directory(io.resolve(worktree, pointer.slice(8)))
    const expectedCommon = io.dirname(io.dirname(entry))
    // Only standard <project>/.git/worktrees/<entry> metadata proves a main root.
    if (io.basename(io.dirname(entry)) !== 'worktrees' || io.basename(expectedCommon) !== '.git') return canonicalPath
    const common = directory(io.resolve(entry, readMetadata(io.resolve(entry, 'commondir'))))
    if (common !== expectedCommon) return canonicalPath
    const project = directory(io.dirname(common))
    if (directory(io.resolve(project, '.git')) !== common
      || io.realpathSync.native(io.resolve(entry, readMetadata(io.resolve(entry, 'gitdir')))) !== gitfile) return canonicalPath
    return project
  } catch (error) {
    // Preserve the old <name>/<branch> fallback only when the first child has
    // no Git marker. A malformed/external flat gitdir must not invent an owner.
    if (!hasGitfile && (error as { code?: string } | undefined)?.code === 'ENOENT' && parts.length > 1) {
      return io.resolve(prefix, parts[0])
    }
    return canonicalPath
  }
}

/** Worktree sessions inherit the base project's policy (mirrors the gate). */
function projectRootOf(cwd: string): string {
  return worktreePolicyRoot(canonicalCwd(cwd), {
    closeSync, constants, existsSync, fstatSync, lstatSync, openSync, readSync, realpathSync, basename, dirname, resolve, sep
  })
}

function isDecision(value: unknown): value is ToolPermissionDecision {
  return value === 'allow' || value === 'ask' || value === 'deny'
}

/** Also serialized into the gate; keep validation independent of module bindings. */
export function parsePermissionFile(value: unknown): ToolPermissionFile {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new Error('工具权限配置格式无效')
  const record = value as Record<string, unknown>
  if (record.version !== 1 || typeof record.projects !== 'object' || record.projects === null || Array.isArray(record.projects)) {
    throw new Error('工具权限配置格式无效')
  }
  const projects: Record<string, ToolPermissionRules> = Object.create(null)
  const categories: ToolPermissionCategory[] = ['read', 'write', 'shell', 'network', 'external']
  for (const [cwd, value] of Object.entries(record.projects)) {
    if (!cwd || typeof value !== 'object' || value === null || Array.isArray(value)) throw new Error('工具权限配置格式无效')
    const rules = {} as ToolPermissionRules
    for (const category of categories) {
      const decision = (value as Record<string, unknown>)[category]
      if (decision !== 'allow' && decision !== 'ask' && decision !== 'deny') throw new Error('工具权限配置格式无效')
      rules[category] = decision
    }
    projects[cwd] = rules
  }
  return { version: 1, projects }
}

/** Longest configured prefix wins; shared by the store and standalone gate. */
function policyKeyFor(projects: Record<string, ToolPermissionRules>, root: string, separator: string): string | null {
  let best = ''
  for (const key of Object.keys(projects)) {
    if ((root === key || root.startsWith(key.endsWith(separator) ? key : key + separator)) && key.length > best.length) best = key
  }
  return best || null
}

function policyRulesFor(projects: Record<string, ToolPermissionRules>, root: string, separator: string): ToolPermissionRules | undefined {
  const key = policyKeyFor(projects, root, separator)
  return key === null ? undefined : projects[key]
}

const DENIED_TOOL_PERMISSION_RULES: ToolPermissionRules = {
  read: 'deny', write: 'deny', shell: 'deny', network: 'deny', external: 'deny'
}

/** Persistent project-scoped policy consumed by Oneiron and its global Pi gate extension. */
export class ToolPermissionStore {
  private data: ToolPermissionFile = { version: 1, projects: {} }
  private loaded = false
  private loadPromise?: Promise<void>
  private loadError?: Error
  private extensionReady = false
  private writeQueue: Promise<void> = Promise.resolve()
  private readonly pending = new Set<Promise<unknown>>()
  private shutdownPromise?: Promise<void>
  private readonly changed = new Set<() => void>()
  private intentRevision = 0
  private readonly leases = new Map<string, { done: Promise<void> }>()

  private enqueue<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.writeQueue.then(operation)
    this.writeQueue = settleJsonQueue(result)
    return result
  }

  /** Holds admission until the underlying execute has actually returned or its process has exited. */
  beginExecution(cwd: string, categories: ToolPermissionCategory[], assertCurrent: () => void): Promise<{ leaseId: string; release(): void }> {
    return this.admit(async () => {
      if (!Array.isArray(categories) || categories.some((category) => !CATEGORIES.includes(category))) throw new Error('无效的工具权限设置')
      await this.getPolicy(cwd)
      assertCurrent()
      if (this.shutdownPromise || this.loadError
        || categories.some((category) => this.currentPolicy(cwd).rules[category] === 'deny')) {
        throw new Error('工具权限策略已拒绝执行')
      }
      let finish!: () => void
      const done = new Promise<void>((resolveDone) => { finish = resolveDone })
      const leaseId = randomUUID()
      this.leases.set(leaseId, { done })
      return { leaseId, release: () => { if (this.leases.delete(leaseId)) finish() } }
    })
  }

  constructor(private readonly userData: () => string) {}

  onChanged(listener: () => void): () => void { this.changed.add(listener); return () => this.changed.delete(listener) }
  /** Current loaded policy only; no loading, backend, auth or model work. */
  getPolicySnapshot(cwd: string): ProjectToolPermissionPolicy {
    if (this.shutdownPromise) return { cwd: resolve(cwd), source: 'default', rules: { ...DENIED_TOOL_PERMISSION_RULES } }
    return this.currentPolicy(cwd)
  }
  private notifyChanged(): void { for (const listener of this.changed) { try { listener() } catch { /* Policy remains authoritative. */ } } }

  get filePath(): string {
    return join(this.userData(), 'oneiron-tool-permissions.json')
  }

  private get extensionPath(): string {
    return join(this.userData(), 'runtime', 'oneiron-tool-permission-extension.ts')
  }

  private admit<T>(operation: () => Promise<T>): Promise<T> {
    if (this.shutdownPromise) return Promise.reject(new Error('工具权限 Store 已关闭'))
    // Install the slot before invoking any operation, including synchronous callbacks.
    const pending = Promise.resolve().then(operation)
    this.pending.add(pending)
    void pending.then(() => this.pending.delete(pending), () => this.pending.delete(pending))
    return pending
  }

  shutdown(): Promise<void> {
    if (!this.shutdownPromise) {
      this.shutdownPromise = Promise.allSettled([...this.pending]).then(async () => {
        try {
          await this.writeQueue
        } finally {
          // A failed policy tail does not end already-admitted execution.
          await Promise.all([...this.leases.values()].map((lease) => lease.done))
        }
      })
    }
    return this.shutdownPromise
  }

  load(): Promise<void> {
    if (this.shutdownPromise) return Promise.reject(new Error('工具权限 Store 已关闭'))
    if (this.loadPromise) return this.loadPromise
    if (this.loaded && !this.loadError) return Promise.resolve()
    // Explicit retries share the same queue as settings and project approvals.
    return this.loadPromise = this.admit(() => this.enqueue(() => this.loadAdmitted()))
      .finally(() => { this.loadPromise = undefined })
  }

  /** Called only from the policy queue; do not wait on a later queued load. */
  private async loadAdmitted(refresh = false): Promise<void> {
    if (this.loaded && !this.loadError && !refresh) return
    let next: ToolPermissionFile
    try { next = await this.readSource() } catch { return }
    const changed = this.loaded && refresh && JSON.stringify(this.data) !== JSON.stringify(next)
    this.data = next
    this.loaded = true
    const recovered = !!this.loadError
    this.loadError = undefined
    if (recovered || changed) this.notifyChanged()
  }

  private recordLoadError(error = new Error('工具权限配置读取失败或格式无效；原文件已保留，请修复配置后重新读取权限设置')): void {
    this.loadError = error
    this.notifyChanged()
  }

  private async readSource(): Promise<ToolPermissionFile> {
    let path: string
    try { path = this.filePath } catch (error) {
      this.recordLoadError(error as Error)
      throw error
    }
    try {
      const parsed = parsePermissionFile(JSON.parse(await readFile(path, 'utf8')))
      const projects: Record<string, ToolPermissionRules> = {}
      for (const [cwd, rules] of Object.entries(parsed.projects)) projects[canonicalCwd(cwd)] = rules
      return { version: 1, projects }
    } catch (error) {
      if ((error as NodeJS.ErrnoException)?.code === 'ENOENT') return { version: 1, projects: {} }
      this.recordLoadError()
      throw this.loadError
    }
  }

  ensureExtension(): Promise<string> {
    return this.admit(() => this.ensureExtensionAdmitted())
  }

  private async ensureExtensionAdmitted(): Promise<string> {
    const path = this.extensionPath
    if (this.extensionReady) return path
    const source = toolPermissionExtensionSource()
    await mkdir(dirname(path), { recursive: true })
    try {
      if (await readFile(path, 'utf8') === source) {
        this.extensionReady = true
        return path
      }
    } catch {
      // Materialize the generated extension as in the shared backend.
    }
    await writeFile(path, source, 'utf8')
    this.extensionReady = true
    return path
  }

  getPolicy(cwd: string): Promise<ProjectToolPermissionPolicy> {
    return this.admit(() => this.enqueue(() => this.getPolicyAdmitted(cwd)))
  }

  private async getPolicyAdmitted(cwd: string): Promise<ProjectToolPermissionPolicy> {
    await this.loadAdmitted()
    if (this.loadError) throw this.loadError
    return this.currentPolicy(cwd)
  }

  private currentPolicy(cwd: string, projects = this.data.projects): ProjectToolPermissionPolicy {
    const normalizedCwd = canonicalCwd(cwd)
    const policyRoot = projectRootOf(cwd)
    const saved = policyRulesFor(projects, policyRoot, sep)
    return {
      cwd: normalizedCwd,
      source: saved ? 'saved' : 'default',
      // Snapshots can be consulted before load or after a failed settings read.
      rules: { ...(!this.loaded || this.loadError ? DENIED_TOOL_PERMISSION_RULES : saved ?? DEFAULT_TOOL_PERMISSION_RULES) }
    }
  }

  readPolicySource(cwd: string, assertCurrent: () => void): Promise<NativeP4PolicySnapshot> {
    return this.admit(() => this.enqueue(async () => {
      assertCurrent()
      await this.loadAdmitted(true)
      assertCurrent()
      if (this.loadError) throw this.loadError
      return this.describePolicy(cwd, this.data.projects)
    }))
  }

  private describePolicy(cwd: string, projects: ToolPermissionFile['projects']): NativeP4PolicySnapshot {
    const local = canonicalCwd(cwd)
    const policyRoot = projectRootOf(cwd)
    const sourceCwd = policyKeyFor(projects, policyRoot, sep)
    const rules = { ...(sourceCwd === null ? DEFAULT_TOOL_PERMISSION_RULES : projects[sourceCwd]) }
    const source = sourceCwd === null ? 'default' : sourceCwd === local && policyRoot === local ? 'local' : 'inherited'
    const revision = createHash('sha256').update(JSON.stringify([local, policyRoot, sourceCwd, ...CATEGORIES.map(key => rules[key])])).digest('hex')
    return { cwd: local, policyRoot, sourceCwd, source, rules, revision }
  }

  setNativePolicy(cwd: string, updates: Partial<ToolPermissionRules> | null, expectedRevision: string, assertCurrent: () => void): Promise<NativeP4PolicySnapshot> {
    const copy = updates === null ? null : { ...updates }
    if (copy && (!Object.keys(copy).length || Object.entries(copy).some(([key, value]) => !CATEGORIES.includes(key as ToolPermissionCategory) || !isDecision(value)))) {
      return Promise.reject(new Error('无效的工具权限设置'))
    }
    return this.mutatePolicy(async () => {
      assertCurrent()
      if (this.loadError) throw this.loadError
      const source = await this.readSource()
      assertCurrent()
      const before = this.describePolicy(cwd, source.projects)
      if (before.revision !== expectedRevision || (copy === null && before.source !== 'local')) throw new Error('权限来源已变更或没有本地规则；请重新读取')
      const projects = { ...source.projects }
      if (copy === null) delete projects[before.policyRoot]
      else projects[before.policyRoot] = { ...before.rules, ...copy }
      const next: ToolPermissionFile = { version: 1, projects }
      const receipt = this.describePolicy(cwd, projects)
      await writeAtomicJson(this.filePath, next, () => {
        assertCurrent()
        if (this.describePolicy(cwd, source.projects).revision !== expectedRevision) throw new Error('权限归属已变更')
        if (copy === null || CATEGORIES.some(key => copy[key] === 'ask' || copy[key] === 'deny')) this.intentRevision++
      })
      this.loaded = true
      this.data = next
      this.notifyChanged()
      return receipt
    })
  }

  private mutatePolicy<T>(operation: () => Promise<T>): Promise<T> {
    return this.admit(() => this.enqueue(operation))
  }

  setPolicy(cwd: string, updates: Partial<ToolPermissionRules> | null, assertCurrent: () => void = () => {}): Promise<ProjectToolPermissionPolicy> {
    try { assertCurrent() } catch (error) { return Promise.reject(error) }
    if (this.shutdownPromise) return Promise.reject(new Error('工具权限 Store 已关闭'))
    const copy = updates === null ? null : { ...updates }
    if (copy && Object.entries(copy).some(([category, decision]) => !CATEGORIES.includes(category as ToolPermissionCategory) || !isDecision(decision))) {
      return Promise.reject(new Error('无效的工具权限设置'))
    }
    // Invalidate captured FD3 approvals without delaying policy publication on execution.
    if (copy === null || CATEGORIES.some((category) => copy[category] === 'ask' || copy[category] === 'deny')) this.intentRevision++
    return this.updatePolicy(cwd, (rules) => copy === null ? null : { ...rules, ...copy }, assertCurrent)
  }

  allowProjectCategories(cwd: string, categories: ToolPermissionCategory[], assertCurrent: () => void = () => {}): Promise<ProjectToolPermissionPolicy> {
    if (this.shutdownPromise) return Promise.reject(new Error('工具权限 Store 已关闭'))
    if (!Array.isArray(categories) || categories.some((category) => !CATEGORIES.includes(category))) return Promise.reject(new Error('无效的工具权限设置'))
    const requested = [...categories]
    const revision = this.intentRevision
    const check = (): void => {
      assertCurrent()
      if (this.intentRevision !== revision) throw new Error('工具权限授权已过期')
    }
    return this.updatePolicy(cwd, (rules) => {
      // A stale approval preserves newly denied categories, including inherited rules.
      if (requested.some((category) => rules[category] === 'deny')) return undefined
      const next = { ...rules }
      for (const category of requested) next[category] = 'allow'
      return next
    }, check)
  }

  private updatePolicy(
    cwd: string,
    update: (rules: ToolPermissionRules) => ToolPermissionRules | null | undefined,
    assertCurrent: () => void
  ): Promise<ProjectToolPermissionPolicy> {
    return this.mutatePolicy(async () => {
      assertCurrent()
      if (this.loadError) throw this.loadError
      const loading = !this.loaded
      if (loading) await this.loadAdmitted()
      if (this.loadError) throw this.loadError
      assertCurrent()
      const source = loading ? this.data : await this.readSource()
      assertCurrent()
      const rules = update(this.currentPolicy(cwd, source.projects).rules)
      if (rules === undefined) {
        this.data = source
        return this.currentPolicy(cwd)
      }
      const projects = { ...source.projects }
      const owner = projectRootOf(cwd)
      if (rules === null) delete projects[owner]
      else projects[owner] = rules
      const next: ToolPermissionFile = { version: 1, projects }
      await writeAtomicJson(this.filePath, next, assertCurrent)
      // Publication is authoritative even if the UI owner retires afterwards.
      this.data = next
      this.notifyChanged()
      return this.currentPolicy(cwd)
    })
  }
}

/**
 * Generated as a CLI extension so it loads before project-local resources and
 * gates built-in plus extension tools in every retained RPC backend.
 * Exported for mocked emitted-source regression tests without starting a backend.
 */
export function toolPermissionExtensionSource(): string {
  return String.raw`import { closeSync, constants, existsSync, fstatSync, lstatSync, openSync, readFileSync, readSync, realpathSync } from "node:fs";
import { basename, dirname, isAbsolute, join, resolve, sep } from "node:path";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";

const MARKER = "__ONEIRON_TOOL_PERMISSION__:";
const CHECKPOINT_MARKER = "__ONEIRON_RUN_CHECKPOINT__";
const CHECKPOINT_READ_ONLY = new Set(["read", "grep", "find", "ls", "oneiron_task", "oneiron_ask_user", "oneiron_channel_read"]);
const DEFAULTS = ${JSON.stringify(DEFAULT_TOOL_PERMISSION_RULES)};
const DENIED = ${JSON.stringify(DENIED_TOOL_PERMISSION_RULES)};
const parsePermissionFile = ${parsePermissionFile.toString()};
const policyKeyFor = ${policyKeyFor.toString()};
const policyRulesFor = ${policyRulesFor.toString()};
const canonicalPolicyCwd = ${canonicalPolicyCwd.toString()};
const permissionExecutionCategories = ${executionCategories.toString()}.bind(null, ${JSON.stringify(creationReads)});
const READ_TOOLS = new Set(["read", "grep", "find", "ls"]);
const WRITE_TOOLS = new Set(["write", "edit"]);
const SHELL_TOOLS = new Set(["bash", "powershell"]);
const ONEIRON_INTERNAL_TOOLS = new Set(["oneiron_task", "oneiron_ask_user", "oneiron_subagents"]);
const DESTRUCTIVE_COMMAND = /(\brm\s+[^\n]*(?:-r|-f|--recursive|--force)|\bsudo\b|\b(?:chmod|chown)\b|\bmkfs\b|\bdd\s+[^\n]*\bof=|\b(?:shutdown|reboot|poweroff)\b|\bgit\s+(?:reset\s+--hard|clean\s+-[^\n]*f|checkout\s+--)|:\s*>\s*\/dev\/sd)/i;
const sessionAllows = new Set();
const MCP_RESOURCE_TOOLS = new Set(["list_mcp_resources", "list_mcp_resource_templates", "read_mcp_resource"]);
let getToolInfo = () => undefined;

function isNativeTool(name) {
  return getToolInfo(name)?.sourceInfo?.source === "builtin";
}

function isOpaqueTool(name) {
  // Legacy adapter entrypoints remain gated even when native MCP replaces them.
  // Server annotations and read/delete names are not trusted authorization.
  return name === "codemode" || name === "mcp" || name === "mcpScript" || name.startsWith("mcp__");
}

function canonical(path) {
  const absolute = resolve(path);
  let cursor = absolute;
  const suffix = [];
  while (true) {
    try { return resolve(realpathSync.native(cursor), ...suffix.reverse()); } catch {
      const parent = dirname(cursor);
      if (parent === cursor) return absolute;
      suffix.push(basename(cursor));
      cursor = parent;
    }
  }
}

const worktreePolicyRoot = ${worktreePolicyRoot.toString()};
function projectRootOf(cwd) {
  return worktreePolicyRoot(canonicalPolicyCwd(cwd, { resolve, realpathSync }), {
    closeSync, constants, existsSync, fstatSync, lstatSync, openSync, readSync, realpathSync, basename, dirname, resolve, sep
  });
}

function readPolicy(cwd) {
  const file = process.env.ONEIRON_TOOL_PERMISSION_CONFIG;
  if (!file) return { ...DEFAULTS };
  try {
    const { projects } = parsePermissionFile(JSON.parse(readFileSync(file, "utf8")));
    const normalized = Object.create(null);
    for (const [path, rules] of Object.entries(projects)) normalized[canonicalPolicyCwd(path, { resolve, realpathSync })] = rules;
    return { ...(policyRulesFor(normalized, projectRootOf(cwd), sep) ?? DEFAULTS) };
  } catch (error) {
    return { ...(error?.code === "ENOENT" ? DEFAULTS : DENIED) };
  }
}

function safeJson(value) {
  try { return JSON.stringify(value, null, 2); } catch { return String(value ?? ""); }
}

// Mirrors the locked SDK 1.12.0 utils/paths.js and tools/path-utils.js.
// Keep local: importing SDK internals would couple this standalone gate to
// packaged module locations.
function sdkNormalizePath(path) {
  if (process.platform === "win32" && path.startsWith("/") && !path.startsWith("//") && !path.includes("\\")) {
    const match = path.match(/^\/(?:mnt\/|cygdrive\/)?([a-z])(?:\/(.*))?$/i);
    if (match) path = match[1].toUpperCase() + ":\\" + (match[2]?.replaceAll("/", "\\") ?? "");
  }
  if (path === "~") return homedir();
  if (path.startsWith("~/") || (process.platform === "win32" && path.startsWith("~\\"))) return join(homedir(), path.slice(2));
  return /^file:\/\//.test(path) ? fileURLToPath(path) : path;
}

function sdkToolPath(path, cwd, lookup) {
  const base = sdkNormalizePath(cwd);
  const placed = spelling => resolve(base, sdkNormalizePath(spelling));
  const resolved = placed(path);
  if (!lookup) return resolved;
  // Vary the supplied name only, never the cwd or expanded home directory.
  const url = path.startsWith("file://");
  const name = url ? fileURLToPath(path) : path;
  const candidates = new Set();
  for (const spelling of new Set([name, name.replace(/[\u00A0\u2000-\u200A\u202F\u205F\u3000]/g, " ")])) {
    const nfd = spelling.normalize("NFD");
    for (const variant of [spelling, spelling.replace(/ (AM|PM)\./gi, "\u202F$1."), nfd,
      spelling.replace(/'/g, "\u2019"), nfd.replace(/'/g, "\u2019")]) {
      candidates.add(url ? resolve(variant) : placed(variant));
    }
  }
  if (candidates.size === 1) return resolved;
  for (const candidate of candidates) {
    try { lstatSync(candidate); return candidate; } catch (error) {
      if (error.code !== "ENOENT") return candidate;
    }
  }
  return resolved;
}

function toolPath(input, cwd, toolName) {
  if (toolName === "oneiron_channel_manage") return input.output ? resolve(cwd, input.output) : undefined;
  if (toolName === "oneiron_reply_image" || toolName === "oneiron_channel_chat") {
    const file = input.operation === "download" ? input.output : input.file;
    return file ? resolve(cwd, file) : undefined;
  }
  if (toolName === "oneiron_outreach") {
    return input.operation === "send" && typeof input.file === "string" && input.file ? resolve(cwd, input.file) : undefined;
  }
  const supplied = input && typeof input.path === "string" ? input.path : "";
  if (!supplied) return undefined;
  if (READ_TOOLS.has(toolName) || WRITE_TOOLS.has(toolName)) return sdkToolPath(supplied, cwd, toolName !== "write");
  return resolve(cwd, supplied.replace(/^@/, ""));
}

function isWithin(root, target) {
  return target === root || target.startsWith(root + sep);
}

function isSensitivePath(path) {
  if (!path) return false;
  const canonicalPath = canonical(path);
  const controlFile = process.env.ONEIRON_TOOL_PERMISSION_CONFIG;
  if (controlFile && isWithin(canonical(resolve(controlFile, "..")), canonicalPath)) return true;
  const normalized = canonicalPath.split(sep).join("/").toLowerCase();
  const name = basename(normalized);
  return name === ".env" || name.startsWith(".env.") || name === ".npmrc" || name === ".netrc" || name === ".git-credentials" || normalized.includes("/.git/") || normalized.endsWith("/.git") || normalized.includes("/.ssh/") || normalized.includes("/.aws/") || normalized.includes("/.gnupg/") || normalized.includes("/.config/gcloud/") || normalized.endsWith("/.kube/config") || normalized.endsWith("/.docker/config.json") || normalized.endsWith("/auth.json");
}

function classify(event, ctx) {
  const toolName = event.toolName;
  const input = event.input && typeof event.input === "object" ? event.input : {};
  const command = SHELL_TOOLS.has(toolName) && typeof input.command === "string" ? input.command : "";
  const opaque = isOpaqueTool(toolName);
  const nativeResource = MCP_RESOURCE_TOOLS.has(toolName) && isNativeTool(toolName);
  const nativeSearch = toolName === "tool_search" && isNativeTool(toolName);
  const privateInput = opaque || nativeResource || nativeSearch;
  const categories = permissionExecutionCategories(toolName, input, ctx.cwd, getToolInfo(toolName));

  const root = canonical(ctx.cwd);
  const projectRoot = projectRootOf(ctx.cwd);
  const toolCwd = READ_TOOLS.has(toolName) || WRITE_TOOLS.has(toolName) || toolName === "oneiron_outreach" || toolName === "oneiron_reply_image" || toolName === "oneiron_channel_chat" || toolName === "oneiron_channel_manage" ? ctx.cwd : root;
  const path = privateInput ? undefined : toolPath(input, toolCwd, toolName);
  const risks = [];
  const paths = path ? [path] : [];
  if ((toolName === "oneiron_reply_image" || toolName === "oneiron_channel_manage") && Array.isArray(input.files)) {
    for (const file of input.files) paths.push(resolve(toolCwd, file));
  }
  if (toolName === "oneiron_group" && input.operation === "send" && Array.isArray(input.images)) {
    for (const file of input.images) if (typeof file === "string") paths.push(resolve(root, file.replace(/^@/, "")));
  }
  if (toolName === "oneiron_speech") {
    for (const file of [input.file, input.output]) if (typeof file === "string") paths.push(resolve(root, file));
  }
  if (toolName === "oneiron_creation") {
    const files = input.op === "assets.import" ? input.args?.paths
      : input.op === "proxies.relink" && Array.isArray(input.args?.links) ? input.args.links.map(link => link?.path)
      : ["assets.relink", "assets.replace", "generate.attach"].includes(input.op) ? [input.args?.path]
      : input.op === "render.batch" && Array.isArray(input.args?.outputs) ? input.args.outputs.map(output => output?.file)
      : input.op === "captions.transcribe" ? [input.args?.model]
      : ["render", "pack", "project.collect", "captions.import", "captions.export", "exchange.import", "exchange.export"].includes(input.op) ? [input.args?.file] : [];
    if (Array.isArray(files)) for (const file of files) if (typeof file === "string") paths.push(resolve(root, file));
  }
  for (const candidate of paths) {
    const canonicalPath = canonical(candidate);
    if (!isWithin(root, canonicalPath) && !isWithin(projectRoot, canonicalPath)
      && !risks.includes("outside-workspace")) risks.push("outside-workspace");
    if (isSensitivePath(canonicalPath) && !risks.includes("sensitive-path")) risks.push("sensitive-path");
  }
  const category = categories.includes("network") ? "network" : categories[0];
  let summary;
  let detail;
  if (privateInput) {
    summary = "运行工具 " + toolName;
    detail = nativeSearch
      ? "只加载工具说明，不执行发现的工具。"
      : nativeResource
        ? "通过 MCP 列出或读取外部资源。"
        : "可读写文件、执行命令、联网和调用外部服务。权限规则仅检查调用，不隔离外部工具。";
    if (toolName === "codemode") detail += "\n脚本可上传输入，用已配置的凭据调用付费 classifier/image 模型，无需再次确认。失败或取消也可能计费。"
      + "\n可能保存临时文件，脚本失败后已执行的操作仍然生效。";
  } else if (toolName === "oneiron_creation" && input.op === "nodes.run") {
    detail = safeJson(input) + "\n按依赖顺序执行，可能上传参考文件并产生多笔生成费用。";
  } else if (toolName === "oneiron_creation" && input.op === "history.delete" && input.args?.confirmed === true && input.args?.preview !== true) {
    detail = safeJson(input) + "\n永久删除历史，节点结果的原件和链接将一并删除。";
  } else if (toolName === "oneiron_creation" && input.args?.remote === true && ["captions.transcribe", "captions.synthesize"].includes(input.op)) {
    summary = "创作语音服务 · " + input.op;
    detail = safeJson(input) + "\\n向已配置的语音接口发送音频或文字，可能产生费用。";
  } else if (toolName === "oneiron_speech") {
    summary = "语音服务 · " + input.op;
    detail = safeJson(input) + (input.remote === true ? "\\n向已配置的语音接口发送音频或文字，可能产生费用。" : "");
  } else if (toolName === "oneiron_relationship") {
    summary = input.operation === "update" ? "登记人物与关系变化" : "查询人物与关系";
    detail = safeJson(input);
  } else if (toolName === "oneiron_avatar") {
    summary = input.operation === "remove" ? "恢复智能体默认头像" : "更换智能体自己的头像";
    detail = safeJson(input);
  } else if (toolName === "oneiron_outreach") {
    const { operation, appId, kind, id, text, media, face } = input;
    const names = ${JSON.stringify(channelNames)};
    const channel = names[input.provider ?? "onebot12"];
    if (operation === "send") {
      summary = channel + " 账号 " + appId + " 向" + (kind === "group" ? "群聊 " : "好友 ") + id + " 发送消息";
      detail = (path ? "将读取本机文件并上传到所选渠道，接收方可查看和保存。\n" : "")
        + safeJson({ text, face, media, file: path });
    } else {
      summary = operation === "accounts" ? "查看本机已绑定的渠道账号"
        : "读取账号 " + appId + (operation === "friends" ? " 的好友列表" : " 的群列表");
      detail = operation === "accounts" && !input.provider ? Object.values(names).join(" / ") : channel;
    }
  } else if (toolName === "oneiron_channel_read") {
    summary = "读取本机外部群聊记录 · " + input.operation;
    detail = safeJson(input) + (input.operation === "unread" ? "\n从最早未读开始，推进本机阅读位置。" : "");
  } else if (toolName === "oneiron_channel_manage") {
    const op = input.operation;
    const action = op === "set_group_leave" ? (input.params?.is_dismiss ? "解散群" : "退出群")
      : op === "send_qzone_msg" ? "发表说说（默认公开）" : op === "delete_friend" ? "删除好友"
      : op === "delete_msg" ? "撤回群消息" : op === "set_group_kick" || op === "set_group_kick_members" ? "移出群成员" : op;
    summary = "渠道管理 · " + (input.appId || "") + " · " + action;
    detail = (input.files?.length ? "将上传本机文件。\n" : "") + safeJson({ ...input, paths });
  } else if (toolName === "oneiron_channel_chat") {
    const labels = { send: "发送消息或文件", forward: "转发消息", recall: "撤回自己的消息", download: "下载附件到电脑",
      poke: "戳一戳", react: input.remove ? "取消回应" : "添加表情回应", reactions: "查看表情回应", read: "标记已读",
      message: "查看消息", history: "查看聊天历史", friends: "查询好友列表", groups: "查询群列表",
      members: "查询本群成员", member: "查看群成员资料", profile: "查看联系人资料" };
    summary = (input.target ? "OneBot 11 · " + input.target.appId + " → " + input.target.id : "当前 OneBot 11 对话") + " · " + labels[input.operation];
    detail = (input.operation === "send" && path ? "将上传本机文件，接收方可查看和保存。\n" : "") + safeJson({ ...input, paths });
  } else if (toolName === "oneiron_reply_image") {
    const operation = input.operation || "send";
    const label = { list: "列出图片", view: "查看图片", save: "收藏图片原件到本机", forget: "移除收藏的本机原件", send: "回复图片",
      stickerList: "查看 账号表情收藏", stickerDetails: "查询 账号收藏详情", stickerSave: "上传并收藏到 渠道账号", stickerView: "查看 账号表情",
      stickerSend: "发送 账号收藏表情", stickerPin: "置顶 账号表情", stickerDelete: "从 渠道账号删除收藏表情", stickerRename: "修改 账号表情描述", download: "下载图片到电脑" };
    summary = (input.target ? "OneBot 11 · " + input.target.appId + " → " + input.target.id : "当前 OneBot 11 对话") + " · " + label[operation];
    detail = (["send", "stickerSend"].includes(operation) ? "图片将发送到目标对话，接收方可查看和保存。\n" : "") + safeJson({ ...input, paths });
  } else if (toolName === "oneiron_channel_connection") {
    summary = input.operation === "list" ? "查看消息渠道连接" :
      (input.operation === "connect" ? "连接" : "断开") + " · " + input.provider + " · " + input.appId;
    detail = input.operation === "disconnect" ? "停止该账号收发，保留绑定、凭据与历史，重启后仍断开。" : safeJson(input);
  } else if (toolName === "oneiron_block_sender") {
    summary = "拉黑本轮发言者";
    detail = "仅加入当前机器人账号的本机黑名单，后续消息将被忽略。平台设置保持原样。";
  } else if (toolName === "oneiron_group" && input.operation === "send") {
    summary = "向群聊发送消息 · " + input.groupId;
    detail = safeJson(input) + (input.images?.length ? "\n图片将复制到群聊记录，供群成员查看。" : "")
      + "\n点名其他成员可能触发模型调用并产生费用。";
  } else if (command) {
    summary = command.replace(/\s+/g, " ").trim();
    detail = command;
    if (DESTRUCTIVE_COMMAND.test(command)) detail += "\n提示：命令含高风险关键词，请核对范围。";
  } else if (path) {
    summary = (category === "write" ? "修改 " : "访问 ") + path;
    detail = path;
  } else {
    summary = "运行工具 " + toolName;
    detail = safeJson(input);
  }
  return { toolName, category, policyCategories: categories, summary, detail, risks };
}

async function checkpointGate(event, ctx, request) {
  // Delegated tools re-enter this gate individually with the parent's context.
  if (event.toolName === "oneiron_subagents" || CHECKPOINT_READ_ONLY.has(event.toolName)) return;
  if (event.toolName === "oneiron_relationship" && event.input.operation !== "update") return;
  if (["oneiron_creation", "oneiron_group", "oneiron_channel_connection", "oneiron_outreach", "oneiron_reply_image", "oneiron_channel_chat", "oneiron_channel_manage", "oneiron_speech"].includes(event.toolName) && !request.policyCategories.includes("write")) return;
  // Native discovery loads schemas, not the discovered tools' side effects.
  if (event.toolName === "tool_search" && isNativeTool(event.toolName)) return;
  if (!ctx.hasUI) return;
  try {
    await ctx.ui.select(CHECKPOINT_MARKER, ["ready"], { signal: event.input?.[Symbol.for("oneiron.subagent.abort")] ?? ctx.signal });
  } catch {
    // A checkpoint failure must never block the tool call itself.
  }
}

async function gate(event, ctx) {
  const subagentSignal = event.input?.[Symbol.for("oneiron.subagent.abort")];
  const signal = subagentSignal ?? ctx.signal;
  const abortReason = subagentSignal ? "子代理已中止" : "工具调用已中止";
  if (signal?.aborted) return { block: true, reason: abortReason };
  const internal = ONEIRON_INTERNAL_TOOLS.has(event.toolName);
  const request = internal ? undefined : classify(event, ctx);
  if (process.env.ONEIRON_POLICY_OWNER_REQUIRED === "1") {
    // The actual execute wrapper consumes this first-party intent. Approval
    // and the lease are acquired together from the live parent policy owner.
    await checkpointGate(event, ctx, request);
    if (signal?.aborted) return { block: true, reason: abortReason };
    try {
      const entry = process.env.ONEIRON_POLICY_CLIENT_ENTRY;
      if (!entry || !isAbsolute(entry)) throw new Error("Missing policy client entry");
      const { pathToFileURL } = await import("node:url");
      const { recordPermissionIntent } = await import(pathToFileURL(entry).href);
      recordPermissionIntent(event, ctx, request);
      return undefined;
    } catch { return { block: true, reason: "所属权限执行端口未就绪" }; }
  }
  const admissionPolicy = readPolicy(ctx.cwd);
  if (request && request.policyCategories.some((category) => admissionPolicy[category] === "deny")) {
    return { block: true, reason: "Oneiron 项目权限策略已拒绝此工具调用" };
  }
  // Nested calls (parentToolCallId included) take exactly the same gate.
  await checkpointGate(event, ctx, request);
  if (signal?.aborted) return { block: true, reason: abortReason };
  if (internal) return undefined;
  const policy = readPolicy(ctx.cwd);
  const decisions = request.policyCategories.map((category) => policy[category] ?? "ask");
  if (decisions.includes("deny")) {
    return { block: true, reason: "Oneiron 项目权限策略已拒绝此工具调用" };
  }

  // models.* has no inner tool_call event. Disclose billing on every outer
  // codemode admission, including all-allow policies, without new risk flags.
  const forced = request.risks.length > 0 || request.toolName === "codemode";
  const sessionKey = request.policyCategories.slice().sort().join("+") + ":" + request.risks.slice().sort().join("+");
  if (!forced && sessionAllows.has(sessionKey)) return undefined;
  if (!forced && decisions.every((decision) => decision === "allow")) return undefined;
  if (!ctx.hasUI) return { block: true, reason: "工具调用需要授权，但当前没有可用界面" };

  const canRemember = !forced;
  const metadata = {
    ...request,
    subagent: typeof event.toolCallId === "string" && event.toolCallId.startsWith("subagent-"),
    cwd: canonical(ctx.cwd),
    sessionPath: ctx.sessionManager.getSessionFile() || undefined,
    canRemember
  };
  const options = ["allow-once"];
  if (!forced) options.push("allow-session");
  if (canRemember) options.push("allow-project");
  options.push("deny");
  let choice;
  try {
    choice = await ctx.ui.select(MARKER + JSON.stringify(metadata), options, { signal });
  } catch {
    // Cancellation, timeout or a failed UI must never grant tool permission.
  }
  if (signal?.aborted) return { block: true, reason: abortReason };
  // Settings can change while the permission dialog is pending. A late
  // positive response must not grant/remember a category which is now denied.
  const currentPolicy = readPolicy(ctx.cwd);
  if (request.policyCategories.some((category) => currentPolicy[category] === "deny")) {
    return { block: true, reason: "Oneiron 项目权限策略已拒绝此工具调用" };
  }
  if (!options.includes(choice)) return { block: true, reason: "工具调用未获用户授权" };
  if (choice === "allow-session") {
    sessionAllows.add(sessionKey);
    return undefined;
  }
  if (choice === "allow-once" || choice === "allow-project") return undefined;
  return { block: true, reason: "工具调用未获用户授权" };
}

export default function (pi) {
  getToolInfo = (name) => pi.getAllTools().find((tool) => tool.name === name);
  pi.on("tool_call", gate);
  if (process.env.ONEIRON_TOOL_PERMISSION_TEST === "1") {
    pi.registerCommand("oneiron-permission-test", {
      description: "Oneiron UI permission protocol test",
      handler: async (_args, ctx) => {
        await gate({ toolName: "write", input: { path: "oneiron-permission-test.txt" } }, ctx);
      }
    });
    pi.registerCommand("oneiron-permission-risk-test", {
      description: "Oneiron high-risk permission protocol test",
      handler: async (_args, ctx) => {
        await gate({ toolName: "bash", input: { command: "rm -rf ./oneiron-permission-risk-test" } }, ctx);
      }
    });
  }
}
`;
}
