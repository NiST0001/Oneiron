import { randomUUID } from 'node:crypto'
import { channelName, type QQOutreachRequest } from '../../../shared/desktop-protocol/bot-channels'
import type { BotCollection } from '../collection'
import type { GroupRunner } from '../groups'
import { recentMessages } from '../groups/context'
import { DeliveryError, type Account, type ChannelEvents, type ConnectionState, type IncomingText, type ReplyPart, type TextAdapter } from './adapter'
import type { ChannelJournal, Delivery } from './journal'
import { accountId, permitted, samePeer } from './registry'
import { QQGroups } from './qq-groups'
import { GroupBatches } from './group-batch'
import { groupWindow, type Entry } from './group-window'
import { groupSettings } from './settings'
import type { ChannelScheduler } from './scheduler'

export class Login {
  readonly controller = new AbortController()
  readonly groups?: QQGroups
  private checked = new Set<string>()
  private running: Promise<void>
  private pending = new Map<Promise<void>, { refresh: () => void; cancel: AbortController }>()
  private outgoing = new Set<Promise<unknown>>()
  private sends = new Set<(revokedRoom?: string) => void>()
  private id: string
  private replied = new Map<string, number>()
  private batches = new GroupBatches(room => groupSettings(this.account, room), entries => this.schedule(entries))
  // The scheduler holds one inference slot per bot across all its logins.
  current?: { id: string; sender: string; signal: AbortSignal }
  state: ConnectionState = 'connecting'
  detail?: string
  problem?: 'agent' | 'send' | 'journal'

  constructor(readonly account: Account, private adapter: TextAdapter, private bots: Pick<BotCollection, 'open'>,
    private runner: GroupRunner, private journal: ChannelJournal, private scheduler: ChannelScheduler,
    private changed: () => void) {
    this.id = accountId(account)
    if (account.provider === 'qq') this.groups = new QQGroups(journal, this.id, revokedRoom => {
      if (revokedRoom) for (const refresh of this.sends) refresh(revokedRoom)
      changed()
    })
    this.controller.signal.addEventListener('abort', () => {
      this.batches.remove(({ seq }) => { this.journal.mark(seq, 'pending'); return true })
      for (const job of this.pending.values()) job.cancel.abort()
    })
    const events: ChannelEvents = {
      state: (state, detail) => {
        if (state === 'online') this.checked.clear()
        this.state = state; this.detail = detail; changed()
      },
      group: (room, state, reset) => {
        if (this.controller.signal.aborted) return
        try {
          if (!this.groups?.update(room, state, reset)) return
          if (!state.joined) this.checked.add(room)
          else if (reset) {
            this.checked.delete(room)
            this.discover(room)
          }
          this.refresh()
        } catch { this.problem = 'journal'; changed() }
      },
      receive: message => {
        if (this.controller.signal.aborted || !permitted(account, message)) return
        try {
          if (message.kind === 'group' && this.groups) {
            const info = this.groups.rooms.get(message.conversation)
            if (info?.joined === false) {
              // A reconnect may have missed GROUP_ADD_ROBOT. Keep the triggering messages
              // in order behind the shared lookup; a live departure invalidates it.
              const room = message.conversation
              if (!this.checked.has(room)) void this.checkGroup(room).then(state => {
                if (!state.joined || this.groups?.rooms.get(room) !== state) return
                this.checked.add(room)
                events.receive(message)
              }).catch(() => {})
              return
            }
            if (info?.member === message.sender) return
            if (!info) this.groups.update(message.conversation, { joined: true })
            this.discover(message.conversation)
          }
          const settings = message.kind === 'group' ? groupSettings(account, message.conversation) : undefined
          if (settings?.mode === 'off' || (settings?.mode === 'mention' && message.optionalReply)) return
          const observe = !this.responds(message) || this.cooling(message)
          const official = !!this.groups && !!settings
          const seq = journal.receive(this.id, message, observe, official && settings.mode !== 'silent')
          if (seq === undefined) {
            if (official && !observe && !message.optionalReply) this.batches.mention(message)
            return
          }
          if (!observe) {
            if (settings) this.batches.push({ message, seq })
            else this.schedule([{ message, seq }])
          }
          changed()
        } catch { this.problem = 'journal'; changed() }
      }
    }
    this.running = adapter.run(events, this.controller.signal)
  }

  configure(next: Pick<Account, 'settings' | 'rooms' | 'groupMode'>) {
    this.account.settings = next.settings
    this.account.rooms = next.rooms
    this.account.groupMode = next.groupMode
    this.refresh()
  }

  private cooling(message: IncomingText) {
    return message.kind === 'group' && !!message.optionalReply &&
      Date.now() - (this.replied.get(message.conversation) ?? -Infinity) <
        groupSettings(this.account, message.conversation).cooldownSeconds * 1000
  }

  private skipped(message: IncomingText) {
    if (!permitted(this.account, message)) return 'blocked'
    if (!this.responds(message) || this.cooling(message)) return 'observed'
  }

  private refresh() {
    for (const refresh of this.sends) refresh()
    this.batches.remove(({ message, seq }) => {
      const state = this.skipped(message)
      if (!state) return false
      this.journal.mark(seq, state)
      return true
    })
    for (const job of this.pending.values()) job.refresh()
  }

  private responds(message: IncomingText) {
    if (message.kind === 'direct') return true
    if (this.groups?.rooms.get(message.conversation)?.joined === false) return false
    const { mode } = groupSettings(this.account, message.conversation)
    return mode === 'auto' || (!message.optionalReply && (mode === 'read' || mode === 'mention'))
  }

  apply(blocked: Account['blocked'], aliases: Record<string, string> | undefined) {
    this.account.aliases = aliases
    this.account.blocked = blocked
    this.refresh()
  }

  private discover(room: string) {
    if (this.checked.has(room) || !this.adapter.groupState) return
    this.checked.add(room)
    // Discovery is best-effort; the settings panel can explicitly refresh the same room.
    void this.checkGroup(room).catch(() => {})
  }

  async checkGroup(room: string) {
    const { signal } = this.controller
    if (!room || !this.groups || !this.adapter.groupState) throw new Error('请选择官方机器人和群')
    signal.throwIfAborted()
    const task = this.groups.lookup(room, async () => {
      const result = await this.adapter.groupState!(room, signal)
      signal.throwIfAborted()
      return result
    })
    this.outgoing.add(task)
    try { return await task } finally { this.outgoing.delete(task) }
  }

  async outreach(request: Exclude<QQOutreachRequest, { operation: 'accounts' }>, toolSignal?: AbortSignal) {
    const cancel = new AbortController()
    const signal = AbortSignal.any([this.controller.signal, cancel.signal, ...(toolSignal ? [toolSignal] : [])])
    let refresh: ((revokedRoom?: string) => void) | undefined
    signal.throwIfAborted()
    const run = async () => {
      if (this.groups && request.operation !== 'send') {
        if (request.operation !== 'groups') throw new Error('QQ 官方机器人仅提供本机已知群')
        const ids = new Set([...this.groups.rooms.keys(), ...this.journal.groupIds(this.id), ...Object.keys(this.account.rooms ?? {})])
        return [...ids].filter(id => this.groups!.rooms.get(id)?.joined !== false &&
          !this.account.blocked?.some(p => p.kind === 'group' && p.id === id))
          .map(id => {
            const info = this.groups!.rooms.get(id)
            return { id, name: this.account.aliases?.['group:' + id] || id, scope: info?.scope,
              proactive: info?.proactive, mode: groupSettings(this.account, id).mode }
          })
      }
      if (request.operation !== 'send') return this.adapter.contacts!(request.operation === 'groups' ? 'group' : 'user', signal)
      const { id, kind, text, face, file, media } = request
      const peer = { id, kind }
      const muted = () => kind === 'group' && ['off', 'silent'].includes(groupSettings(this.account, id).mode)
      const active = () => !muted() && !this.account.blocked?.some(p => samePeer(p, peer))
      if (muted()) throw new Error('此群已关闭发言')
      if (!active()) throw new Error('目标已加入此账号的黑名单')
      refresh = revokedRoom => {
        if (!active() || (kind === 'group' && revokedRoom === id)) cancel.abort()
      }
      this.sends.add(refresh)
      if (this.groups) {
        if (kind !== 'group' || face != null) throw new Error('QQ 官方渠道支持主动发送群文字、图片、语音或视频')
        if (this.groups.rooms.get(id)?.joined === false && this.checked.has(id)) throw new Error('机器人已退出该群，请重新核对群权限')
        const state = await this.checkGroup(id)
        if (!state.joined || !state.proactive) throw new Error('请在 QQ 群中开启机器人主动发言权限')
      }
      const allowed = () => active() && !signal.aborted && (!this.groups || this.groups.rooms.get(id)?.proactive === true)
      if (!allowed()) throw new Error('已取消群消息发送')
      const receipt = await this.adapter.send!(peer, { text, face, file, kind: media }, signal, allowed)
      const { id: messageId, refIdx } = typeof receipt === 'string' ? { id: receipt, refIdx: undefined } : receipt
      const summary = [text, face != null && '[表情 ' + face + ']', media && '[' + media + ']'].filter(Boolean).join(' ')
      try {
        if (kind === 'group') this.replied.set(id, Date.now())
        this.journal.outgoing(this.id, peer, messageId, summary, refIdx)
        this.changed()
      } catch { this.problem = 'journal'; this.changed() }
      return { messageId }
    }
    const task = run()
    this.outgoing.add(task)
    try { return await task } finally {
      if (refresh) this.sends.delete(refresh)
      this.outgoing.delete(task)
    }
  }

  retry(seq: number) {
    const message = this.journal.retry(this.id, seq)
    this.schedule([{ message, seq }])
  }

  private schedule(batch: Entry[]) {
    const { message: m, seq } = batch.at(-1)!
    const grouped = m.kind === 'group'
    const cancel = new AbortController(), { signal } = cancel
    const chat = JSON.stringify([this.id, m.kind, m.conversation])
    const expires = m.expiresAt ?? this.adapter.expiresAt?.(m)
    const expired = () => expires !== undefined && Date.now() >= expires
    const active = () => !signal.aborted && permitted(this.account, m) && this.responds(m)
    let stage: Delivery = 'queued'
    let stale = false
    const refresh = () => {
      if (signal.aborted) return
      if (!permitted(this.account, m)) return cancel.abort('blocked')
      if (!this.responds(m)) return cancel.abort('observed')
      if (!grouped || stage !== 'queued') return
      stale = true
      batch = batch.filter(entry => {
        if (entry.seq === seq) return true
        const state = this.skipped(entry.message)
        if (!state) return true
        this.journal.mark(entry.seq, state)
        return false
      })
    }
    const mark = (state: Delivery, detail?: string, answer?: string, rest?: string, replyId?: string | ReplyPart[]) => {
      if (stage === 'queued') {
        for (const entry of batch.slice(0, -1)) {
          this.journal.mark(entry.seq, !permitted(this.account, entry.message) ? 'blocked'
            : state === 'pending' ? 'pending' : state === 'running' ? 'merged' : 'observed')
        }
      }
      this.journal.mark(seq, state, detail, answer, rest, replyId)
      stage = state
      this.changed()
    }
    const stopped = () => {
      if (!active()) {
        if (signal.reason === 'blocked' || !permitted(this.account, m)) mark('blocked')
        else if ((signal.reason === 'observed' || !this.responds(m)) && stage === 'queued') mark('observed')
        else mark(stage === 'queued' ? 'pending' : 'interrupted')
      } else if (expired()) mark('expired')
      else if (stage === 'queued' && this.cooling(m)) mark('observed')
      else return false
      return true
    }
    const run = async () => {
      if (stopped()) return
      const bot = await this.bots.open(this.account.botId)
      if (stopped()) return
      const previous = this.journal.history(this.id, m, grouped ? 1 : bot.settings.contextTurns, bot.botId, bot.name, seq)
      let answer = !m.media?.length && m.text === '继续' ? previous.rest : ''
      if (!answer) {
        const member = { botId: bot.botId, name: bot.name, duty: '' }
        let room = grouped ? groupWindow(this.journal, this.account, bot, batch) : undefined
        let media = room?.media ?? m.media ?? []
        stale = false
        const dispatch = (mediaFiles: string[]) => this.scheduler.run(bot.botId, signal, async () => {
          if (stopped()) return
          if (stale) {
            const old = media
            room = groupWindow(this.journal, this.account, bot, batch)
            media = room.media
            stale = false
            // Release the bot slot and the old temporary files before preparing changed inputs.
            if (media.length !== old.length || media.some((item, i) => item !== old[i])) return 'refresh' as const
          }
          const name = grouped ? this.account.aliases?.['group:' + m.conversation] || m.conversation : m.kind
          const provider = channelName(this.account.provider)
          const topic = grouped ? chat : JSON.stringify([this.account.provider, this.account.appId, m.kind, m.conversation, m.sender])
          const group = { id: topic, name: `${provider} · ${name}`, host: bot.botId, members: [member], mode: 'mention' as const, announcement: '' }
          const messages = room?.messages ?? recentMessages([...previous.messages, { seq: seq * 2, botId: null, name: m.nickname || m.sender,
            text: m.text, time: m.timestamp ?? Date.now(), notice: 0, quote: previous.quote }], bot.settings)
          const turn = { id: randomUUID(), group, member, messages, phase: 'direct' as const, externalChannel: true, channelRoom: room?.channelRoom, channelProvider: this.account.provider, optionalReply: m.optionalReply, expires }
          mark('running')
          this.current = { id: turn.id, sender: m.sender, signal }
          try {
            return await this.runner(bot, mediaFiles.length ? { ...turn, mediaFiles } : turn, signal, event => {
              if (event.stage === 'busy') mark('busy')
              else if (event.stage === 'starting' && stage === 'busy') mark('running')
            }, () => false)
          } finally { this.current = undefined }
        })
        const prepare = () => media.length ? this.adapter.withMedia!(media, signal, dispatch) : dispatch([])
        let result = await prepare()
        while (result === 'refresh') result = await prepare()
        if (!result) return
        this.journal.record(seq, result.usage)
        if (stopped()) return
        if (result.error || !result.text) throw new Error('Agent failed')
        if (m.optionalReply && result.text.trim() === '[[PASS]]') {
          mark('ignored')
          return
        }
        answer = result.text
      }
      if (stopped()) return
      mark('sending')
      const result = await this.adapter.reply(m, answer, signal, active)
      if (!active()) { stopped(); return }
      this.problem = undefined
      if (grouped) this.replied.set(m.conversation, Date.now())
      mark(result?.rest ? 'more' : 'sent', '', result?.sent ?? answer, result?.rest, result?.parts ?? result?.messageId)
    }
    const task = this.scheduler.run(chat, signal, run).catch(error => {
      if (stopped()) return
      this.problem = stage === 'sending' ? 'send' : 'agent'
      const partial = error instanceof DeliveryError ? error : undefined
      if (grouped && partial?.sent) this.replied.set(m.conversation, Date.now())
      mark('failed', partial?.message ?? this.problem, partial?.sent, '', partial?.parts)
    }).catch(() => { this.problem = 'journal'; this.changed() }).finally(() => this.pending.delete(task))
    this.pending.set(task, { refresh, cancel })
    this.changed()
  }

  async stop() {
    this.controller.abort()
    await Promise.all([this.running, ...this.pending.keys(), Promise.allSettled(this.outgoing)])
  }
}
