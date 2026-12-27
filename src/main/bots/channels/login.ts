import { randomUUID } from 'node:crypto'
import type { QQOutreachRequest } from '../../../shared/desktop-protocol/bot-channels'
import type { BotCollection } from '../collection'
import type { GroupRunner } from '../groups'
import { recentMessages } from '../groups/context'
import { DeliveryError, type Account, type ConnectionState, type IncomingText, type TextAdapter } from './adapter'
import type { ChannelJournal, Delivery } from './journal'
import { accountId, permitted, samePeer } from './registry'
import type { ChannelScheduler } from './scheduler'

export class Login {
  readonly controller = new AbortController()
  private running: Promise<void>
  private pending = new Map<Promise<void>, { message: IncomingText; cancel: AbortController }>()
  private outgoing = new Set<Promise<unknown>>()
  private id: string
  // The scheduler holds one inference slot per bot across all its logins.
  current?: { id: string; sender: string; signal: AbortSignal }
  state: ConnectionState = 'connecting'
  detail?: string
  problem?: 'agent' | 'send' | 'journal'

  constructor(readonly account: Account, private adapter: TextAdapter, private bots: Pick<BotCollection, 'open'>,
    private runner: GroupRunner, private journal: ChannelJournal, private scheduler: ChannelScheduler,
    private changed: () => void) {
    this.id = accountId(account)
    this.controller.signal.addEventListener('abort', () => {
      for (const job of this.pending.values()) job.cancel.abort()
    })
    this.running = adapter.run({
      state: (state, detail) => { this.state = state; this.detail = detail; changed() },
      receive: message => {
        if (this.controller.signal.aborted || !permitted(account, message)) return
        try {
          const seq = journal.receive(this.id, message)
          if (seq !== undefined) this.schedule(message, seq)
        } catch { this.problem = 'journal'; changed() }
      }
    }, this.controller.signal)
  }

  apply(blocked: Account['blocked']) {
    this.account.blocked = blocked
    for (const job of this.pending.values()) if (!permitted(this.account, job.message)) job.cancel.abort()
  }

  async outreach(request: Exclude<QQOutreachRequest, { operation: 'accounts' }>) {
    const { signal } = this.controller
    signal.throwIfAborted()
    const run = async () => {
      if (request.operation !== 'send') return this.adapter.contacts!(request.operation === 'groups' ? 'group' : 'user', signal)
      const { id, kind, text, face, file, media } = request
      const peer = { id, kind }
      const active = () => !this.account.blocked?.some(p => samePeer(p, peer))
      if (!active()) throw new Error('目标已加入此账号的黑名单')
      if (kind === 'group' && this.account.groupMode === 'off') throw new Error('此账号已设为仅私聊')
      const messageId = await this.adapter.send!(peer, { text, face, file, kind: media }, signal, active)
      const summary = [text, face != null && '[表情 ' + face + ']', media && '[' + media + ']'].filter(Boolean).join(' ')
      try {
        this.journal.outgoing(this.id, peer, messageId, summary)
        this.changed()
      } catch { this.problem = 'journal'; this.changed() }
      return { messageId }
    }
    const task = run()
    this.outgoing.add(task)
    try { return await task } finally { this.outgoing.delete(task) }
  }

  retry(seq: number) {
    const message = this.journal.retry(this.id, seq)
    this.schedule(message, seq)
  }

  private schedule(m: IncomingText, seq: number) {
    const cancel = new AbortController(), { signal } = cancel
    const chat = JSON.stringify([this.id, m.kind, m.conversation, m.sender])
    const expires = m.expiresAt ?? this.adapter.expiresAt?.(m)
    const expired = () => expires !== undefined && Date.now() >= expires
    const active = () => !signal.aborted && permitted(this.account, m)
    let stage: Delivery = 'queued'
    const mark = (state: Delivery, detail?: string, answer?: string, rest?: string) => {
      this.journal.mark(seq, state, detail, answer, rest)
      stage = state
      this.changed()
    }
    const stopped = () => {
      if (!active()) {
        if (!permitted(this.account, m)) mark('blocked')
        else mark(stage === 'queued' ? 'pending' : 'interrupted')
      } else if (expired()) mark('expired')
      else return false
      return true
    }
    const run = async () => {
      if (stopped()) return
      const bot = await this.bots.open(this.account.botId)
      if (stopped()) return
      const previous = this.journal.history(this.id, m, bot.settings.contextTurns, bot.botId, bot.name)
      let answer = !m.media?.length && m.text === '继续' ? previous.rest : ''
      if (!answer) {
        const member = { botId: bot.botId, name: bot.name, duty: '' }
        const group = { id: chat, name: `${this.account.provider} · ${m.kind}`, host: bot.botId, members: [member], mode: 'mention' as const, announcement: '' }
        const messages = recentMessages([...previous.messages, { seq: seq * 2, botId: null, name: m.nickname || m.sender,
          text: m.text, time: m.timestamp ?? Date.now(), notice: 0 }], bot.settings)
        const turn = { id: randomUUID(), group, member, messages, phase: 'direct' as const, externalChannel: true, channelProvider: this.account.provider, optionalReply: m.optionalReply, expires }
        const dispatch = (mediaFiles: string[]) => this.scheduler.run(bot.botId, signal, async () => {
          if (stopped()) return
          mark('running')
          this.current = { id: turn.id, sender: m.sender, signal }
          try {
            return await this.runner(bot, mediaFiles.length ? { ...turn, mediaFiles } : turn, signal, event => {
              if (event.stage === 'busy') mark('busy')
              else if (event.stage === 'starting' && stage === 'busy') mark('running')
            }, () => false)
          } finally { this.current = undefined }
        })
        const result = m.media?.length
          ? await this.adapter.withMedia!(m.media, signal, dispatch) : await dispatch([])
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
      mark(result?.rest ? 'more' : 'sent', '', result?.sent ?? answer, result?.rest)
    }
    const task = this.scheduler.run(chat, signal, run).catch(error => {
      if (stopped()) return
      this.problem = stage === 'sending' ? 'send' : 'agent'
      const partial = error instanceof DeliveryError ? error : undefined
      mark('failed', partial?.message ?? this.problem, partial?.sent)
    }).catch(() => { this.problem = 'journal'; this.changed() }).finally(() => this.pending.delete(task))
    this.pending.set(task, { message: m, cancel })
    this.changed()
  }

  async stop() {
    this.controller.abort()
    await Promise.all([this.running, ...this.pending.keys(), Promise.allSettled(this.outgoing)])
  }
}
