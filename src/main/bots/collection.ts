import { randomUUID } from 'node:crypto'
import { mkdir, readFile, readdir, realpath, rm, unlink } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { botThinkingLevel, type AvatarImage, type Bot, type BotChannel, type BotDraft, type BotRun } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import type { SessionModelPreferenceStore } from '../app-settings'
import { PostgresRuntime } from '../postgres/runtime'
import { BotRepository, readJson, reflecting, type BotSummary, type Identity } from './repository'
import { botStoragePaths, homeDirectoryBase, type BotPaths } from './storage-layout'
import type { CognitionPage } from './cognition/store'
import { mindOf, thoughtRange, thoughtRangeDefaults, type ThoughtRange } from '../../shared/bots'
import { reflectionTiming } from './evolution/state'
import { readMood, thoughtStatus } from './evolution/reflection'
import { WakeSchedule } from './autonomy/wakeup'
import { historyPage } from './operation-history'
import { BotMemory } from '../memory/bot-memory'

type Entry = { paths: BotPaths; identity: Identity; location?: string } & Pick<BotSummary, 'reflecting' | 'people' | 'mood' | 'thoughtRange'>
const locationSuffix = '.location.json'

export class BotCollection {
  readonly root: string
  portrait?: {
    encode(bytes: Uint8Array, image: AvatarImage): Promise<Uint8Array>
    changed(botId: string, avatar: string | null): void
  }
  channels?: Pick<import('./channels').BotChannels, 'recentChannels' | 'connection' | 'readGroup' | 'blockSender' | 'channelManage' | 'channelChat' | 'replyImage' | 'outreach' | 'deliveryStatus'>
  groups?: Pick<import('./groups').BotGroups, 'memberRequest' | 'recentGroups'>
  private readonly entries = new Map<string, Entry>()
  private readonly opened = new Map<string, Promise<BotRepository>>()
  private readonly deleting = new Set<string>()
  private readonly sessions = new Map<string, BotRepository>()
  private readonly directories = new Map<string, string>()
  private readonly memory = new Map<BotRepository, BotMemory>()

  constructor(userData: string, private readonly agentDir: string,
    private readonly preferences?: SessionModelPreferenceStore) { this.root = join(userData, 'bots') }

  conversationModel(path: string | null) {
    const selected = path && this.preferences?.getSessionModel(path)
    return selected ? { provider: selected.provider, id: selected.modelId } : undefined
  }

  async resetConversationModel(path: string, expected: Bot['model'], current: () => void) {
    await this.preferences?.deleteSessionModel(path, () => {
      current()
      const choice = this.conversationModel(path)
      if (choice && (choice.provider !== expected.provider || choice.id !== expected.id)) {
        throw new Error('对话模型已更改，请重新打开配置。')
      }
    })
  }

  async list() {
    const { rows: entries } = await this.summaries()
    for (const { row, ...entry } of entries) this.entries.set(row.botId, entry)
    return entries.map(({ row }) => row)
  }

  async usageSessionRoots() {
    const { rows, failed } = await this.summaries(true)
    return { paths: rows.map(({ paths }) => paths.sessions), failed }
  }

  // External homes have one profile-local pointer each. Never scan their siblings.
  private async summaries(forUsage = false) {
    const folders = await readdir(this.root, { withFileTypes: true }).catch(error => {
      if (error.code === 'ENOENT') return []
      throw error
    })
    const rows = []
    let failed = false
    for (const folder of folders) {
      const local = join(this.root, folder.name)
      const external = folder.isFile() && folder.name.endsWith(locationSuffix)
      if (!external && !folder.isDirectory()) continue
      try {
        const home = external ? (await readJson<{ root: string } | null>(local, null))?.root : local
        if (!home) { failed = true; continue }
        const paths = botStoragePaths(home)
        const summary: BotSummary | null = forUsage
          ? JSON.parse(await readFile(paths.summary, 'utf8'))
          : await readJson<BotSummary | null>(paths.summary, null)
        if (!summary || (forUsage && !summary.botId) || (external && folder.name !== summary.botId + locationSuffix)) {
          failed = true
          continue
        }
        if (this.deleting.has(summary.botId)) continue
        const { organizationId, reflecting, people, mood, thoughtRange, ...row } = summary
        rows.push({ row, paths, reflecting, people, mood, thoughtRange, identity: { botId: row.botId, organizationId }, ...(external ? { location: local } : {}) })
      } catch (error) {
        if (!forUsage) throw error
        // Only an external pointer establishes ownership before bot.json is found.
        if (external || (error as NodeJS.ErrnoException).code !== 'ENOENT') failed = true
      }
    }
    return { rows, failed }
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
  private wake?: (cwd: string, path: string, id: string, signal: AbortSignal) => Promise<string>

  async reflectionEnabled(id: string, due = false) {
    // Older summaries have no reflection setting. Read their profile on first dispatch.
    const enabled = this.entries.get(id)?.reflecting
    if (enabled !== undefined) return enabled
    const repo = due ? await this.get(id) : await this.opened.get(id)
    return repo ? reflecting(await repo.read()) : undefined
  }

  onThoughtChanged?: (id: string) => void

  async thoughtTiming(id: string): Promise<Awaited<ReturnType<typeof reflectionTiming>> & { range: ThoughtRange }> {
    const entry = this.entries.get(id)
    const timing = entry ? await reflectionTiming(entry.paths.runtime, entry.people, entry.mood) : { pace: 100 }
    return { ...timing, range: entry?.thoughtRange ?? thoughtRangeDefaults }
  }

  schedule(id: string) {
    let schedule = this.schedules.get(id)
    if (!schedule) {
      schedule = new WakeSchedule(this.entries.get(id)!.paths.runtime, async (plan, signal) => {
        const bot = await this.open(id)
        signal.throwIfAborted()
        return this.wake?.(bot.cwd, bot.sessionPath!, plan, signal) ?? 'retired'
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

  async remove(id: string, stopSession?: (sessionPath: string) => Promise<void>,
    captureSession?: (sessionPath: string) => Promise<void>,
    channels?: Pick<import('./channels').BotChannels, 'stopBot' | 'start'>) {
    if (!this.entries.has(id)) await this.list()
    if (this.deleting.has(id)) throw new Error('智能体正在删除')
    const entry = this.entries.get(id)
    if (!entry) throw new Error('找不到智能体')
    this.deleting.add(id)
    try {
      await channels?.stopBot(id)
      await this.opening.get(id)?.catch(() => undefined)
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
      let warning: string | undefined
      if (captureSession) {
        const report = (error: unknown) => {
          console.warn('[oneiron] usage capture:', error)
          warning = '用量采集失败；智能体已按明确操作删除，原账本保留。'
        }
        const files = await readdir(entry.paths.sessions, { withFileTypes: true }).catch(error => {
          if (error.code !== 'ENOENT') report(error)
          return []
        })
        for (const file of files) {
          if (file.isFile() && file.name.endsWith('.jsonl')) {
            await captureSession(join(entry.paths.sessions, file.name)).catch(report)
          }
        }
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
      return warning
    } finally {
      this.deleting.delete(id)
      if (this.entries.has(id)) {
        await channels?.start().catch(() => console.warn('[oneiron] 智能体消息渠道恢复失败'))
      }
    }
  }

  async create(draft: BotDraft, directory?: string) {
    const range = thoughtRange(draft.settings.thoughts)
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
    this.entries.set(identity.botId, { paths, identity, thoughtRange: range })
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

  async status(repo: BotRepository, page?: CognitionPage, wakeOffset?: number) {
    const bot = await repo.read(), settings = bot.settings
    const meta = (name: string) => readJson(join(repo.paths.runtime, name + '.json'), null)
    const cognitive = settings.mode === 'cognition'
    const roles = cognitive ? ['understanding', 'decision', 'action', 'memory'] as const : ['action'] as const
    const runs = this.activity.get(repo)
    const agents = roles.map(role => ({ role, model: (role === 'action' ? this.conversationModel(bot.sessionPath) : undefined)
      ?? (role === 'memory' ? settings.memoryProfile.model : settings.models[role]) ?? bot.model,
      thinkingLevel: botThinkingLevel(settings, role), run: runs?.get(role) }))
    const action = agents.find(agent => agent.role === 'action')
    if (action?.run?.channelTurn) {
      const delivery = this.channels?.deliveryStatus(bot.botId, action.run.channelTurn)
      Object.assign(action, { delivery })
      // Keep the model run intact. Only the matched channel journal knows what actually went out.
      if (cognitive && action.run.status === 'completed' && delivery?.state === 'ignored'
        && (delivery.detail === 'empty' || delivery.detail === 'control')) {
        action.run = { ...action.run, status: 'failed',
          error: delivery.detail === 'empty' ? '未发送：行动没有正文' : '未发送：仅有控制标记' }
      }
    }
    const wake = runs?.get('wakeup')
    const { enabled, next } = await this.schedule(bot.botId).read()
    const wakeup = { enabled, next, history: wakeOffset == null ? undefined : historyPage(repo.paths.runtime, 'wakeup', wakeOffset, 10) }
    const common = { cognitive, wakeup, agents: wake ? [...agents, { role: 'wakeup', run: wake }] : agents, lastError: await meta('last-error'), now: Date.now() }
    if (!cognitive) {
      const { enabled, state, lastDay } = await repo.soulPolicy()
      return { ...common, daily: (await repo.memorySettings()).progress, soul: { enabled, state, lastDay },
        collection: ['retain', 'daily'].map(role => runs?.get(role)).filter(Boolean) }
    }
    const { accounts, ...state } = await this.memories(repo).cognition.status(bot, page)
    const workers = state.workers.map(({ session, worker: w }) => ({ session, model: w.model, thinkingLevel: w.thinkingLevel,
      closed: w.ended, runId: w.runId, run: runs?.get(session) }))
    const mind = mindOf(settings)
    return { ...common, ...state, workers, mind, persona: settings.persona, reflecting: reflecting(bot),
      emotion: mind.mood ? await readMood(repo.paths.runtime) : null, reflection: await thoughtStatus(repo.paths.runtime, accounts),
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
    return async (operation, signal) => {
      if (operation.action === 'thought.changed') {
        this.onThoughtChanged?.(repo.identity.botId)
        return null
      }
      if (operation.action === 'activity') {
        const { run } = operation
        runs.set(run.session ?? run.role, run)
        return null
      }
      if (operation.action === 'avatar') {
        if (!this.portrait) throw new Error('头像服务未启用')
        const { image } = operation
        const avatar = image ? Buffer.from(await this.portrait.encode(
          await readFile(resolve(repo.paths.files, image.path.replace(/^@/, ''))), image)).toString('base64') : null
        await repo.setAvatar(avatar)
        this.portrait.changed(repo.identity.botId, avatar)
        return null
      }
      if (operation.action === 'channelConnection') {
        if (!this.channels) throw new Error('消息渠道未启用')
        const { request, turnId } = operation
        if (request.operation === 'list') return this.channels.outreach(repo.identity.botId, { operation: 'accounts' })
        return this.channels.connection(repo.identity.botId, request.provider, request.appId,
          request.operation === 'connect', 'agent', turnId, signal)
      }
      if (operation.action === 'channelManage' || operation.action === 'channelChat' || operation.action === 'replyImage' || operation.action === 'blockSender' || operation.action === 'outreach' || operation.action === 'channelRead') {
        if (!this.channels) throw new Error('消息渠道未启用')
        if (operation.action === 'channelManage') return this.channels.channelManage(repo.identity.botId, operation.request, signal)
        if (operation.action === 'channelChat') return this.channels.channelChat(repo.identity.botId, operation.turnId, operation.request, signal)
        if (operation.action === 'replyImage') return this.channels.replyImage(repo.identity.botId, operation.turnId, operation.request, signal)
        if (operation.action === 'channelRead') return this.channels.readGroup(repo.identity.botId, operation.request)
        return operation.action === 'outreach' ? this.channels.outreach(repo.identity.botId, operation.request, signal)
          : this.channels.blockSender(repo.identity.botId, operation.turnId)
      }
      if (operation.action === 'recentGroups') {
        const topics = this.groups?.recentGroups(repo.identity.botId, profile.settings.contextTurns, operation.except) ?? []
        return topics.concat(this.channels?.recentChannels(profile) ?? [])
      }
      if (operation.action === 'group') {
        if (!this.groups) throw new Error('群聊服务未启用')
        const { request, turnId } = operation
        if (request.operation === 'send' && request.images?.length) {
          const images = request.images.map(path => resolve(repo.paths.files, path.replace(/^@/, '')))
          return this.groups.memberRequest(repo.identity.botId, { ...request, images }, turnId, signal)
        }
        return this.groups.memberRequest(repo.identity.botId, request, turnId)
      }
      if (operation.action === 'wakeup') return this.schedule(repo.identity.botId).update(operation.edit)
      if (operation.action === 'wake.claim') return this.schedule(repo.identity.botId).claim(operation.id)
      if (operation.action === 'profile') {
        profile = await repo.read()
        if (profile.status !== 'active') throw new Error('智能体已归档')
        profile.pluginIds = await repo.plugins()
        profile.wakeup = await this.schedule(repo.identity.botId).read()
        return { ...profile, conversationModel: this.conversationModel(profile.sessionPath) }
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
