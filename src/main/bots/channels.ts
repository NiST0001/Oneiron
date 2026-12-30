import { currentProvider, storageProvider, isChannelBridge, isMessageProvider, type ChannelReadRequest, type ChannelSettings, type ChannelOutreachRequest } from '../../shared/desktop-protocol/bot-channels'
import { aborted } from 'node:util'
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { JsonSettingsStore, writeAtomicJson } from '../atomic-json-file'
import type { BotCollection } from './collection'
import type { GroupRunner } from './groups'
import type { Peer } from './channels/adapter'
import { systemCredentials } from './channels/credentials'
import { ChannelJournal } from './channels/journal'
import { editSettings, groupSettings, settingsSnapshot } from './channels/settings'
import { Login } from './channels/login'
import { singlePost } from './channels/replies'
import { bridgeEndpoint, identifyAccount } from './channels/identify'
import { accountId, adapters, editPeer, samePeer, variable, type Binding } from './channels/registry'
import { ChannelScheduler } from './channels/scheduler'

type Directory = Pick<BotCollection, 'list' | 'open'>
type Change = Pick<Binding, 'provider' | 'appId' | 'secret' | 'endpoint' | 'groupMode'> & { preferences?: { room: string; settings: Partial<ChannelSettings> | null }; block?: Peer & { enabled: boolean }; alias?: Peer & { name: string } }
export type HistoryAction = { provider: string; appId: string; seq: number; directory: string }

export class BotChannels extends JsonSettingsStore {
  private file: string
  private journal: ChannelJournal
  private scheduler = new ChannelScheduler()
  private logins = new Map<string, Login>()
  private active = new Set<string>()
  private dirty = new Set<string>()
  private retired = false
  private discovery = new AbortController()
  private identifying = new Set<Promise<string>>()
  private bindings?: Binding[]

  constructor(root: string, private bots: Directory, private runner: GroupRunner, private factories = adapters,
    private credentials = systemCredentials, private publish?: (botId: string) => void) {
    super('Bot channels')
    this.file = join(root, 'channels.json')
    this.journal = new ChannelJournal(root)
  }

  providers() { return Object.keys(this.factories) }

  deliveryStatus(botId: string, turn: string) { return this.journal.deliveryStatus(botId, turn) }

  recentChannels(bot: Pick<import('../../shared/bots').Bot, 'botId' | 'name' | 'settings'>) {
    if (bot.settings.channelIndependentContext) return []
    const accounts = this.bindings?.filter(a => a.botId === bot.botId && isMessageProvider(a.provider) && !a.detached)
    return accounts?.length ? this.journal.recentChannels(accounts.map(accountId), bot) : []
  }

  private notify(botId: string) {
    if (!this.publish || this.dirty.has(botId)) return
    this.dirty.add(botId)
    queueMicrotask(() => {
      this.dirty.delete(botId)
      if (!this.retired) this.publish?.(botId)
    })
  }

  private async accounts(): Promise<Binding[]> {
    if (this.bindings) return this.bindings
    const data = await readFile(this.file, 'utf8').catch(error => {
      if (error.code === 'ENOENT') return '[]'
      throw error
    })
    try { return this.bindings = (JSON.parse(data) as Binding[]).map(a => ({ ...a, provider: currentProvider(a.provider) })) } catch { throw new Error('消息渠道配置读取失败') }
  }

  private async release(ref?: string) {
    if (ref && ref !== 'env') await this.credentials.remove(ref).catch(() => console.warn('[oneiron] 旧渠道凭据清理失败'))
  }

  // A replacement gets its own credential reference. Only release the old one
  // after publication, and discard staged credentials if publication fails.
  private async commit(accounts: Binding[], migrate = false, beforePublish?: () => void) {
    const staged: string[] = []
    try {
      const next: Binding[] = []
      for (const binding of accounts) {
        if (!binding.secret || (!migrate && this.bindings?.includes(binding))) { next.push(binding); continue }
        let ref: string | undefined
        try {
          ref = await this.credentials.store(binding.secret)
          if (await this.credentials.read(ref) !== binding.secret) throw new Error('系统凭据库写入失败')
        } catch (error) {
          await this.release(ref)
          if (!migrate) throw error
          next.push(binding)
          continue
        }
        staged.push(ref)
        const saved = { ...binding, ref }
        delete saved.secret
        next.push(saved)
      }
      if (!migrate || staged.length) await writeAtomicJson(this.file, next, beforePublish)
      this.bindings = next
      return next
    } catch (error) {
      await Promise.all(staged.map(ref => this.release(ref)))
      throw error
    }
  }

  private async prepareLogin(a: Binding, supplied?: string) {
    const secret = supplied ?? (a.ref === 'env' ? (process.env[variable(a)] ?? process.env[variable({ ...a, provider: storageProvider(a.provider) })] ?? '') : a.ref ? await this.credentials.read(a.ref).catch(() => '') : '')
    if (this.retired || (!secret && (!isChannelBridge(a.provider) || a.ref || a.secret))) return
    const account = { ...a, secret }
    const adapter = this.factories[a.provider]!(account)
    return () => new Login(account, adapter, this.bots, this.runner, this.journal, this.scheduler, () => this.notify(a.botId))
  }

  private async sync(accounts: Binding[]) {
    this.active = new Set(accounts.length ? (await this.bots.list()).filter(b => b.status === 'active').map(b => b.botId) : [])
    const wanted = new Map(accounts.filter(a => !a.detached && !a.disconnectedBy && this.active.has(a.botId)).map(a => [accountId(a), a]))
    for (const [id, login] of this.logins) {
      if (wanted.has(id)) continue
      await login.stop()
      this.logins.delete(id)
    }
    for (const [id, a] of wanted) {
      if (this.retired || this.logins.has(id)) continue
      const start = await this.prepareLogin(a)
      if (start && !this.retired) this.logins.set(id, start())
    }
  }

  setAccess(botId: string, enabled: boolean, owners: string) {
    for (const login of this.logins.values()) {
      if (login.account.botId !== botId) continue
      login.channelYolo = enabled
      login.setOwners(owners)
    }
  }

  stopBot(botId: string) {
    // The collection hides this Bot from sync until removal settles. Keep its
    // bindings and journal intact while delivery and memory receipts drain.
    return this.enqueue(async () => {
      this.active.delete(botId)
      const stops = [...this.logins].filter(([, login]) => login.account.botId === botId).map(([id, login]) => {
        this.logins.delete(id)
        return login.stop()
      })
      const failure = (await Promise.allSettled(stops)).find(result => result.status === 'rejected')
      if (failure) throw failure.reason
    })
  }

  start() {
    return this.enqueue(async () => {
      const accounts = await this.accounts()
      await this.sync(accounts.some(a => a.secret) ? await this.commit(accounts, true) : accounts)
    })
  }

  private snapshot(a: Binding) {
    const id = accountId(a), login = this.logins.get(id)
    const activity = this.journal.activity(id)
    const groups = a.provider === 'qq' ? login?.groups?.rooms ?? this.journal.qqGroups(id) : undefined
    const groupIds = [...new Set([...this.journal.groupIds(id), ...(groups?.keys() ?? [])])]
    const recent: Peer[] = []
    const add = (peer: Peer) => {
      if (recent.length < 20 && !recent.some(p => samePeer(p, peer))) recent.push(peer)
    }
    for (const row of activity) {
      if (row.sender) add({ kind: 'user', id: String(row.sender) })
      if (row.kind === 'group') add({ kind: 'group', id: String(row.room) })
    }
    return { provider: a.provider, appId: a.appId, endpoint: a.endpoint, ...settingsSnapshot(a),
      groupIds, qqGroups: groups && Object.fromEntries(groups), blocked: a.blocked, aliases: a.aliases, recent, activity,
      pending: this.journal.pending(id), disconnectedBy: a.disconnectedBy, state: a.disconnectedBy ? 'disconnected' : login?.state ?? (a.detached ? 'detached' : a.secret ? 'migration'
        : this.active.has(a.botId) ? 'credential' : 'paused'), detail: login?.detail, problem: login?.problem }
  }

  private rows(accounts: Binding[], botId: string) {
    return accounts.filter(a => a.botId === botId).map(a => this.snapshot(a))
  }

  history(botId: string, operation: string, args: HistoryAction) {
    return this.enqueue(async () => {
      const accounts = await this.accounts()
      const id = accountId({ ...args, botId })
      const binding = accounts.find(a => accountId(a) === id)
      if (!binding) throw new Error('请选择消息渠道')
      let file: string | undefined
      if (operation === 'channel.export') file = await this.journal.export(id, args.directory)
      else if (operation === 'channel.retry') {
        const login = this.logins.get(id)
        if (!login || login.state !== 'online') throw new Error('请先连接机器人')
        login.retry(args.seq)
      } else if (operation === 'channel.clear') {
        this.journal.clear(id, !!binding.detached)
        if (binding.detached) await this.commit(accounts.filter(a => a !== binding))
      }
      return { channels: this.rows(await this.accounts(), botId), file }
    })
  }

  private async savePeer(accounts: Binding[], existing: Binding, edit: Parameters<typeof editPeer>[1]) {
    const next = editPeer(existing, edit)
    const saved = await this.commit(accounts.map(a => a === existing ? next : a))
    this.logins.get(accountId(existing))?.apply(next.blocked, next.aliases)
    return saved
  }

  readGroup(botId: string, request: ChannelReadRequest) {
    const accounts = (this.bindings ?? []).filter(a => a.botId === botId && !a.detached &&
      (!request.provider || request.provider === a.provider) && (!request.appId || request.appId === a.appId))
    const readable = (a: Binding, room: string) => {
      const settings = groupSettings(a, room)
      return settings.mode !== 'off' && settings.proactiveRead && !a.blocked?.some(p => p.kind === 'group' && p.id === room)
    }
    if (request.operation === 'list') return accounts.flatMap(a => this.journal.groupIds(accountId(a))
      .filter(room => readable(a, room))
      .map(room => ({ provider: a.provider, appId: a.appId, room, name: a.aliases?.['group:' + room] })))
    const [a] = accounts
    if (!a || !request.provider || !request.appId || !request.room || !readable(a, request.room)) throw new Error('该群未开放主动阅读')
    return this.journal.readGroup(accountId(a), request, a.blocked?.filter(p => p.kind === 'user').map(p => p.id) ?? [])
  }

  async checkGroup(botId: string, appId: string, room: string) {
    const login = this.logins.get(accountId({ botId, provider: 'qq', appId }))
    if (!login || login.state !== 'online') throw new Error('请先连接官方机器人')
    await login.checkGroup(room)
  }

  async outreach(botId: string, request: ChannelOutreachRequest, signal?: AbortSignal) {
    const provider = request.provider ?? 'onebot12'
    if (request.operation === 'accounts') {
      return (this.bindings ?? []).filter(a => a.botId === botId && isMessageProvider(a.provider) && (!request.provider || a.provider === provider) && !a.detached)
        .map(a => ({ provider: a.provider, appId: a.appId, groupMode: a.groupMode, state: a.disconnectedBy ? 'disconnected' : this.logins.get(accountId(a))?.state ?? 'offline', disconnectedBy: a.disconnectedBy }))
    }
    const login = this.logins.get(accountId({ botId, provider, appId: request.appId }))
    if (!login || login.state !== 'online') throw new Error('请先连接对应的渠道账号')
    return login.outreach(request.operation === 'send' ? singlePost(request) : request, signal)
  }

  private oneBotTurn(botId: string, turnId: string) {
    const login = [...this.logins.values()].find(l => l.account.botId === botId &&
      l.account.provider === 'onebot11' && l.current.has(turnId))
    const turn = login?.current.get(turnId)
    if (!turn || login?.state !== 'online') throw new Error('渠道消息已结束或账号已离线')
    return turn
  }

  private targetLogin(botId: string, appId: string) {
    const login = this.logins.get(accountId({ botId, provider: 'onebot11', appId }))
    if (!login || login.state !== 'online') throw new Error('请先连接对应的 OneBot 11 账号')
    return login
  }

  async replyImage(botId: string, turnId: string, request: import('../../shared/bots').ChannelPictureRequest, signal?: AbortSignal) {
    if (!request.operation || request.operation === 'send') request = singlePost(request)
    if (request.target) return this.targetLogin(botId, request.target.appId).targetAction({ picture: request }, request.target, signal)
    return this.oneBotTurn(botId, turnId).replyImage(request, signal)
  }

  async channelManage(botId: string, request: import('../../shared/bots').ChannelManageRequest, signal?: AbortSignal) {
    const provider = 'onebot11'
    if (request.operation === 'accounts') return this.outreach(botId, { provider, operation: 'accounts' }, signal)
    const login = this.logins.get(accountId({ botId, provider, appId: request.appId }))
    if (!login) throw new Error('请选择已绑定的 OneBot 11 账号')
    return login.manage(request, signal)
  }

  async channelChat(botId: string, turnId: string, request: import('../../shared/bots').ChannelChatRequest, signal?: AbortSignal) {
    if (request.operation === 'send') request = singlePost(request)
    if (request.target) return this.targetLogin(botId, request.target.appId).targetAction({ chat: request }, request.target, signal)
    return this.oneBotTurn(botId, turnId).chat(request, signal)
  }

  async connection(botId: string, provider: string, appId: string, enabled: boolean,
    actor: 'user' | 'agent', turnId?: string, signal?: AbortSignal) {
    const source = turnId ? [...this.logins.values()].find(l => l.account.botId === botId && l.current.has(turnId)) : undefined
    const turn = turnId && source ? source.current.get(turnId) : undefined
    if (turnId && !turn?.owner) throw new Error('仅主人可操作消息渠道')
    const id = accountId({ botId, provider, appId })
    const check = () => {
      if (this.retired) throw new Error('消息渠道已关闭')
      if (turn && (turn.signal.aborted || source?.current.get(turnId!) !== turn)) throw new Error('渠道消息已结束')
      signal?.throwIfAborted()
    }
    let selfStop = false
    const change = this.enqueue(async () => {
      const accounts = await this.accounts()
      const binding = accounts.find(a => accountId(a) === id && !a.detached)
      if (!binding) throw new Error('请选择已绑定账号')
      check()
      if (actor === 'agent' && binding.disconnectedBy === 'user') throw new Error('此账号已手动断开，请在界面恢复连接')
      const disconnectedBy = enabled ? undefined : actor
      const next = { ...binding, disconnectedBy }
      const login = this.logins.get(id)
      // Only startup, archive and binding changes reconcile the whole directory.
      let start
      if (enabled && !login) {
        if (!this.active.has(botId)) throw new Error('智能体未启用')
        start = await this.prepareLogin(next)
        if (!start) throw new Error('请检查系统凭据库或环境变量')
        check()
      }
      if (binding.disconnectedBy !== disconnectedBy) {
        await this.commit(accounts.map(a => a === binding ? next : a), false, check)
      }
      if (!enabled && login) {
        selfStop = login === source
        await login.stop()
        this.logins.delete(id)
      } else if (start) {
        if (this.retired) throw new Error('消息渠道已关闭')
        this.logins.set(id, start())
      }
      this.notify(botId)
    })
    // A self-disconnect drains this very tool. Only the operation that published
    // that disconnect may complete on abort; the queue still owns login.stop().
    if (source && turn) {
      await Promise.race([change, aborted(source.controller.signal, turn)])
      if (!selfStop) source.controller.signal.throwIfAborted()
    } else await change
    return { provider, appId, enabled, disconnectedBy: enabled ? undefined : actor }
  }

  async blockSender(botId: string, turnId: string) {
    const login = [...this.logins.values()].find(l => l.account.botId === botId &&
      isMessageProvider(l.account.provider) && l.current.has(turnId))
    const turn = login?.current.get(turnId)
    if (!login || !turn) throw new Error('渠道消息已结束')
    const save = this.enqueue(async () => {
      const accounts = await this.accounts()
      const existing = accounts.find(a => accountId(a) === accountId(login.account))
      if (!existing || turn.signal.aborted || login.current.get(turnId) !== turn) throw new Error('渠道消息已结束')
      await this.savePeer(accounts, existing, { kind: 'user', id: turn.sender, enabled: true })
      this.notify(botId)
    })
    // Unlinking a login drains its runner inside this same queue. Release the
    // waiting tool on retirement; the queue still owns the actual write.
    const { signal } = login.controller
    await Promise.race([save, aborted(signal, turn)])
    signal.throwIfAborted()
  }

  async update(botId: string, change?: Change | 'delete') {
    if (change && change !== 'delete' && change.secret !== undefined && isChannelBridge(change.provider)) {
      const { provider } = change
      const endpoint = bridgeEndpoint(provider, change.endpoint, change.appId.trim())
      let appId = change.appId.trim()
      if (!appId) {
        const task = identifyAccount({ botId, provider, endpoint, appId, secret: change.secret.trim() }, this.discovery.signal)
        this.identifying.add(task)
        try { appId = await task } finally { this.identifying.delete(task) }
      }
      change = { ...change, endpoint, appId }
    }
    return this.applyChange(botId, change)
  }

  private applyChange(botId: string, change?: Change | 'delete') {
    return this.enqueue(async () => {
      let accounts = await this.accounts()
      if (!change) return this.rows(accounts, botId)
      const affected = accounts.filter(a => a.botId === botId && (change === 'delete' ||
        (a.appId === change.appId.trim() && a.provider === change.provider)))
      const existing = affected[0]
      let replacement: Binding | undefined
      let start
      if (change === 'delete') {
        if (!existing) return []
        accounts = accounts.filter(a => a.botId !== botId)
      } else {
        const { provider, secret } = change, appId = change.appId.trim()
        const bridge = isChannelBridge(provider)
        if (!Object.hasOwn(this.factories, provider) || !appId || (!bridge && secret !== undefined && !secret.trim())) {
          throw new Error(bridge ? '请填写机器人账号' : '请填写 AppID 和 AppSecret')
        }
        if (change.preferences) {
          if (!existing || existing.detached) throw new Error('请选择已绑定账号')
          const { room, settings } = change.preferences
          const next = editSettings(existing, room, settings)
          accounts = await this.commit(accounts.map(a => a === existing ? next : a))
          this.logins.get(accountId(existing))?.configure(next)
          return this.rows(accounts, botId)
        }
        const edit = change.block ?? change.alias
        if (edit) {
          if (!existing) throw new Error('请选择用户或群')
          accounts = await this.savePeer(accounts, existing, edit)
          return this.rows(accounts, botId)
        }
        if (secret !== undefined) {
          if (accounts.some(a => !a.detached && a.provider === provider && a.appId === appId && a.botId !== botId)) {
            throw new Error('该机器人已绑定其他智能体')
          }
          const next: Binding = { botId, provider, appId, disconnectedBy: existing?.disconnectedBy, settings: existing?.settings, rooms: existing?.rooms,
            groupMode: change.groupMode ?? existing?.groupMode, blocked: existing?.blocked, aliases: existing?.aliases }
          if (bridge) {
            next.endpoint = change.endpoint
            next.groupMode ??= 'mention'
          }
          if (secret.trim() === 'env') next.ref = 'env'
          else if (secret.trim()) next.secret = secret.trim()
          // Resolve only this binding before publishing or retiring its previous login.
          if (!this.active.has(botId)) {
            const bot = (await this.bots.list()).find(b => b.botId === botId)
            if (!bot) throw new Error('请选择智能体')
            if (bot.status === 'active') this.active.add(botId)
          }
          if (this.active.has(botId) && !next.disconnectedBy) {
            start = await this.prepareLogin(next, next.secret)
            if (!start) throw new Error('请检查系统凭据库或环境变量')
            replacement = next
          }
          accounts = existing ? accounts.map(a => a === existing ? next : a) : [...accounts, next]
        } else if (existing) {
          accounts = accounts.map(a => a === existing ? { botId, provider, appId, detached: true,
            groupMode: existing.groupMode, settings: existing.settings, rooms: existing.rooms, blocked: existing.blocked, aliases: existing.aliases } : a)
        }
      }
      accounts = await this.commit(accounts)
      for (const a of affected) {
        const id = accountId(a)
        await this.logins.get(id)?.stop()
        this.logins.delete(id)
        if (change === 'delete') this.journal.clear(id, true)
        await this.release(a.ref)
      }
      if (replacement && start && !this.retired) this.logins.set(accountId(replacement), start())
      return this.rows(accounts, botId)
    })
  }

  retire() {
    this.retired = true
    this.discovery.abort()
    for (const login of this.logins.values()) login.controller.abort()
  }

  override async shutdown() {
    this.retire()
    await Promise.allSettled(this.identifying)
    await super.shutdown()
    await Promise.all([...this.logins.values()].map(login => login.stop()))
    this.logins.clear()
    this.journal.close()
  }
}
