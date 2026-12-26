import { randomUUID } from 'node:crypto'
import { mkdir, readdir, realpath, rm, unlink } from 'node:fs/promises'
import { join } from 'node:path'
import { botThinkingLevel, type Bot, type BotChannel, type BotDraft, type BotRun } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import { PostgresRuntime } from '../postgres/runtime'
import { BotRepository, readJson, type BotSummary, type Identity } from './repository'
import { botStoragePaths, homeDirectoryBase, type BotPaths } from './storage-layout'
import type { CognitionPage } from './cognition/store'
import { mindOf } from '../../shared/bots'
import { readMood, reviews } from './reflection'
import { WakeSchedule } from './wakeup'
import { BotMemory } from '../memory/bot-memory'

type Entry = { paths: BotPaths; identity: Identity; location?: string }
const locationSuffix = '.location.json'

export class BotCollection {
  readonly root: string
  private readonly entries = new Map<string, Entry>()
  private readonly opened = new Map<string, Promise<BotRepository>>()
  private readonly deleting = new Set<string>()
  private readonly sessions = new Map<string, BotRepository>()
  private readonly directories = new Map<string, string>()
  private readonly memory = new Map<BotRepository, BotMemory>()

  constructor(userData: string, private readonly agentDir: string) { this.root = join(userData, 'bots') }

  // External homes have one profile-local pointer each. Never scan their siblings.
  async list() {
    const folders = await readdir(this.root, { withFileTypes: true }).catch(error => {
      if (error.code === 'ENOENT') return []
      throw error
    })
    const rows = []
    for (const folder of folders) {
      const local = join(this.root, folder.name)
      const external = folder.isFile() && folder.name.endsWith(locationSuffix)
      if (!external && !folder.isDirectory()) continue
      const home = external ? (await readJson<{ root: string } | null>(local, null))?.root : local
      if (!home) continue
      const paths = botStoragePaths(home)
      const summary = await readJson<BotSummary | null>(paths.summary, null)
      if (!summary || (external && folder.name !== summary.botId + locationSuffix) || this.deleting.has(summary.botId)) continue
      const { organizationId, ...row } = summary
      this.entries.set(row.botId, { paths, identity: { botId: row.botId, organizationId }, ...(external ? { location: local } : {}) })
      rows.push(row)
    }
    return rows
  }

  private start({ paths, identity }: Entry, create?: BotDraft) {
    const pg = new PostgresRuntime(paths)
    const pending = pg.start(create?.settings.mode)
      .then(() => new BotRepository(paths, identity, pg))
    this.opened.set(identity.botId, pending)
    void pending.catch(() => this.opened.delete(identity.botId))
    return pending
  }

  private readonly schedules = new Map<string, WakeSchedule>()
  private wake?: (cwd: string, path: string, id: string) => Promise<string>

  schedule(id: string) {
    let schedule = this.schedules.get(id)
    if (!schedule) {
      schedule = new WakeSchedule(this.entries.get(id)!.paths.runtime, async plan => {
        const bot = await this.open(id)
        return this.wake?.(bot.cwd, bot.sessionPath!, plan) ?? 'retired'
      })
      this.schedules.set(id, schedule)
    }
    return schedule
  }

  async startWakeups(wake: NonNullable<BotCollection['wake']>) {
    this.wake = wake
    for (const row of await this.list()) if (this.wake === wake && row.status === 'active') this.schedule(row.botId).activate(true)
  }

  stopWakeups() {
    this.wake = undefined
    for (const schedule of this.schedules.values()) schedule.activate(false)
  }

  async get(id: string) {
    if (this.deleting.has(id)) throw new Error('智能体正在删除')
    if (!this.entries.has(id)) await this.list()
    if (this.deleting.has(id)) throw new Error('智能体正在删除')
    const entry = this.entries.get(id)
    if (!entry) throw new Error('找不到智能体')
    return this.opened.get(id) ?? this.start(entry)
  }

  async remove(id: string, stopSession?: (sessionPath: string) => Promise<void>) {
    if (this.deleting.has(id)) throw new Error('智能体正在删除')
    if (!this.entries.has(id)) await this.list()
    const entry = this.entries.get(id)
    if (!entry) throw new Error('找不到智能体')
    this.deleting.add(id)
    try {
      const repo = await this.opened.get(id)?.catch(() => undefined)
      if (stopSession) {
        const paths = [...this.sessions].filter(([, owner]) => owner.identity.botId === id).map(([path]) => path)
        for (const path of paths) await stopSession(path)
      }
      await this.schedules.get(id)?.shutdown()
      this.schedules.delete(id)
      if (repo) {
        await this.memory.get(repo)?.drain()
        await repo.pg.shutdown()
      }
      await rm(entry.paths.root, { recursive: true, force: true })
      if (entry.location) await unlink(entry.location).catch(error => {
        if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
      })
      this.entries.delete(id)
      this.opened.delete(id)
      for (const [path, owner] of this.sessions) if (owner.identity.botId === id) this.sessions.delete(path)
      for (const [cwd, directory] of this.directories) if (directory === entry.paths.sessions) this.directories.delete(cwd)
      if (repo) {
        this.memory.delete(repo)
        this.activity.delete(repo)
      }
    } finally {
      this.deleting.delete(id)
    }
  }

  async create(draft: BotDraft, directory?: string) {
    const base = homeDirectoryBase(draft.name)
    await mkdir(this.root, { recursive: true })
    const parent = directory ? await realpath(directory) : this.root
    const external = parent !== this.root && parent !== await realpath(this.root)
    const used = new Set(await readdir(parent))
    let leaf = base
    for (let i = 2; used.has(leaf); i++) leaf = `${base} ${i}`
    const paths = botStoragePaths(join(parent, leaf))
    const identity = { botId: randomUUID(), organizationId: randomUUID() }
    await mkdir(paths.root)
    await Promise.all([paths.files, paths.sessions, paths.runtime].map(path => mkdir(path)))
    await mkdir(join(paths.files, 'tools'))
    const repo = await this.start({ paths, identity }, draft)
    const bot = await repo.save(draft, true)
    if (external) await writeAtomicJson(join(this.root, identity.botId + locationSuffix), { root: paths.root })
    this.entries.set(identity.botId, { paths, identity })
    if (this.wake) this.schedule(identity.botId).activate(true)
    return bot
  }

  private readonly opening = new Map<string, Promise<Bot>>()

  open(id: string) {
    let pending = this.opening.get(id)
    if (!pending) {
      pending = this.openSession(id).finally(() => this.opening.delete(id))
      this.opening.set(id, pending)
    }
    return pending
  }

  private async openSession(id: string) {
    const repo = await this.get(id)
    const bot = await repo.open()
    this.sessions.set(bot.sessionPath!, repo)
    this.directories.set(bot.cwd, repo.paths.sessions)
    return bot
  }

  sessionDirectory(cwd: string) { return this.directories.get(cwd) }
  botIdForSession(path: string) { return this.sessions.get(path)?.identity.botId }

  memories(repo: BotRepository) {
    let memory = this.memory.get(repo)
    if (!memory) this.memory.set(repo, memory = new BotMemory(repo, this.agentDir))
    return memory
  }

  private readonly activity = new Map<BotRepository, Map<string, BotRun>>()

  async status(repo: BotRepository, page?: CognitionPage) {
    const bot = await repo.read(), settings = bot.settings
    const meta = (name: string) => readJson(join(repo.paths.runtime, name + '.json'), null)
    const cognitive = settings.mode === 'cognition'
    const roles = cognitive ? ['understanding', 'decision', 'action', 'memory'] as const : ['action'] as const
    const runs = this.activity.get(repo)
    const agents = roles.map(role => ({ role, model: (role === 'memory' ? settings.memoryProfile.model : settings.models[role]) ?? bot.model,
      thinkingLevel: botThinkingLevel(settings, role), run: runs?.get(role) }))
    const wake = runs?.get('wakeup')
    const common = { cognitive, agents: wake ? [...agents, { role: 'wakeup', run: wake }] : agents, lastError: await meta('last-error'), now: Date.now() }
    if (!cognitive) {
      const { enabled, state, lastDay } = await repo.soulPolicy()
      return { ...common, daily: (await repo.memorySettings()).progress, soul: { enabled, state, lastDay },
        collection: ['retain', 'daily'].map(role => runs?.get(role)).filter(Boolean) }
    }
    const state = await this.memories(repo).cognition.status(bot, page)
    const workers = state.workers.map(({ session, worker: w }) => ({ session, model: w.model, thinkingLevel: w.thinkingLevel,
      closed: w.ended, runId: w.runId, run: runs?.get(session) }))
    const mind = mindOf(settings)
    return { ...common, ...state, workers, mind, persona: settings.persona, reflecting: !!(settings.reflection && reviews(mind, settings.reflection === 'proactive') && bot.embedding),
      emotion: mind.mood ? await readMood(repo.paths.runtime) : null, reflection: await meta('reflection'),
      cognition: await meta('cognition') }
  }

  channel(sessionPath?: string, pipe?: NodeJS.EventEmitter): BotChannel | undefined {
    const repo = sessionPath && this.sessions.get(sessionPath)
    if (!repo) return
    let profile: Bot
    const runs = new Map<string, BotRun>()
    this.activity.set(repo, runs)
    pipe?.once('close', () => {
      for (const run of runs.values()) if (run.status === 'running') run.status = 'disconnected'
    })
    return async operation => {
      if (operation.action === 'activity') {
        const { run } = operation
        runs.set(run.session ?? run.role, run)
        return null
      }
      if (operation.action === 'wakeup') return this.schedule(repo.identity.botId).update(operation.edit)
      if (operation.action === 'wake.claim') return this.schedule(repo.identity.botId).claim(operation.id)
      if (operation.action === 'profile') {
        profile = await repo.read()
        if (profile.status !== 'active') throw new Error('智能体已归档')
        profile.pluginIds = await repo.plugins()
        profile.wakeup = await this.schedule(repo.identity.botId).read()
        return profile
      }
      return this.memories(repo).execute(profile, operation)
    }
  }

  async shutdown() {
    this.stopWakeups()
    await Promise.all([...this.schedules.values()].map(schedule => schedule.shutdown()))
    await Promise.all([...this.memory.values()].map(memory => memory.drain()))
    const opened = await Promise.allSettled(this.opened.values())
    await Promise.all(opened.flatMap(result => result.status === 'fulfilled' ? [result.value.pg.shutdown()] : []))
  }
}
