import { randomUUID } from 'node:crypto'
import type { ChannelPictureRequest, QQChatRequest } from '../../../shared/bots'
import { nativeAttachmentMimeType } from '../../../shared/desktop-protocol/native-attachments'
import { pictureAction } from './onebot11/library'
import { channelName, type QQOutreachRequest } from '../../../shared/desktop-protocol/bot-channels'
import type { BotCollection } from '../collection'
import type { ChannelMemory, GroupRunner, GroupTurn } from '../groups'
import { recentMessages } from '../groups/context'
import { DeliveryError, type Account, type ChannelEvents, type ConnectionState, type IncomingText, type Outgoing, type Peer, type ReplyLine, type ReplyPart, type TextAdapter } from './adapter'
import { attributedReply, type ReplyLink } from './journal/groups'
import type { ChannelJournal, Delivery } from './journal'
import { accountId, permitted, samePeer } from './registry'
import { QQGroups } from './qq-groups'
import { channelPersonId, channelTopic, ownerBatch } from './identity'
import { GroupBatches } from './group-batch'
import { groupMedia, groupWindow, type Entry } from './group-window'
import { groupSettings } from './settings'
import { groupReplyLines, pauseReply, replyLines, sendReplies } from './replies'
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
  private expanded = new WeakSet<IncomingText>()
  private replied = new Map<string, number>()
  private batches: GroupBatches
  readonly current = new Map<string, {
    sender: string; signal: AbortSignal; owner: boolean; revokeIfNeeded: (owners: string) => void
    chat: (request: QQChatRequest, signal?: AbortSignal) => Promise<unknown>
    replyImage: (request: ChannelPictureRequest, signal?: AbortSignal) => ReturnType<typeof pictureAction>
  }>()
  channelYolo?: boolean
  private owners?: string

  setOwners(owners: string) {
    this.owners = owners
    for (const turn of this.current.values()) if (turn.owner) turn.revokeIfNeeded(owners)
  }
  state: ConnectionState = 'connecting'
  detail?: string
  problem?: 'agent' | 'send' | 'journal'

  constructor(readonly account: Account, private adapter: TextAdapter, private bots: Pick<BotCollection, 'open'>,
    private runner: GroupRunner, private journal: ChannelJournal, private scheduler: ChannelScheduler,
    private changed: () => void) {
    this.id = accountId(account)
    this.batches = new GroupBatches(room => groupSettings(account, room), entries => this.schedule(entries, true), account.provider === 'qq')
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
          if (message.notice) {
            if (message.kind === 'group' && groupSettings(account, message.conversation).mode === 'off') return
            if (journal.recordNotice(this.id, message)) changed()
            return
          }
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
          if (account.provider === 'onebot11' && message.media?.length) journal.indexPictures(seq, message.id, message.media)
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

  private indexSent(seq: number, messageId: string, input: Outgoing, count: number) {
    this.journal.indexPictures(seq, messageId, Array.from({ length: count }, (_, i) => {
      const picture = input.pictures?.[i]
      const file = picture && 'file' in picture ? picture.file : input.file
      const mime = file ? nativeAttachmentMimeType(file) : picture && 'face' in picture ? 'image/gif' : undefined
      return { url: '', name: '', mime: mime ?? 'image/jpeg', author: this.account.appId,
        face: picture && 'face' in picture ? picture.face : undefined }
    }))
  }

  async targetAction(action: { chat: QQChatRequest } | { picture: ChannelPictureRequest }, peer: Peer, toolSignal?: AbortSignal) {
    const signal = toolSignal ? AbortSignal.any([this.controller.signal, toolSignal]) : this.controller.signal
    const group = peer.kind === 'group'
    if (!/^[1-9]\d*$/.test(peer.id) || !Number.isSafeInteger(Number(peer.id))) throw new Error('请指定 QQ 号或群号')
    const current: IncomingText = { kind: group ? 'group' : 'direct', conversation: peer.id, sender: group ? '' : peer.id, id: '', text: '' }
    const chat = 'chat' in action ? action.chat : undefined
    const reading = chat ? ['history', 'message', 'download'].includes(chat.operation) : 'picture' in action &&
      (action.picture.id != null || !!action.picture.ids?.length || action.picture.operation === 'list')
    const sending = chat ? ['send', 'forward', 'poke', 'react'].includes(chat.operation) : 'picture' in action &&
      (!action.picture.operation || ['send', 'qqSend'].includes(action.picture.operation))
    const active = () => {
      if (signal.aborted || this.state !== 'online' || this.account.blocked?.some(p => samePeer(p, peer))) return false
      if (!group) return true
      const settings = groupSettings(this.account, peer.id)
      return settings.mode !== 'off' && (!reading || settings.proactiveRead) && (!sending || settings.mode !== 'silent')
    }
    const check = () => { if (!active()) throw new Error('目标离线、已屏蔽或群设置未开放该操作') }
    const record = (part: ReplyPart, input?: Outgoing, count = 0) => {
      if (group) this.replied.set(peer.id, Date.now())
      try {
        const seq = this.journal.outgoing(this.id, peer, part.id, part.text)
        if (input) this.indexSent(seq, part.id, input, count)
        this.changed()
      } catch { this.problem = 'journal'; this.changed() }
    }
    const run = async () => {
      check()
      if ('chat' in action) {
        const { result, sent } = await this.adapter.chat!(current, action.chat, signal, active)
        if (sent) record(sent)
        else check()
        return result
      }
      return pictureAction(action.picture, this.account, current, this.journal, this.adapter, signal, active, async (input, count) => {
        check()
        const receipt = await this.adapter.send!(peer, input, signal, active)
        const messageId = typeof receipt === 'string' ? receipt : receipt.id
        record({ id: messageId, text: '[图片]'.repeat(count) + (input.text ? ' ' + input.text : '') }, input, count)
        return { messageId }
      })
    }
    const task = run()
    this.outgoing.add(task)
    try { return await task } finally { this.outgoing.delete(task) }
  }

  async manage(request: import('../../../shared/bots').QQManageRequest, toolSignal?: AbortSignal) {
    const signal = toolSignal ? AbortSignal.any([this.controller.signal, toolSignal]) : this.controller.signal
    signal.throwIfAborted()
    if (request.operation === 'notifications') {
      const { count, before } = request.params ?? {}
      return this.journal.notifications(this.id, Number(count ?? 30), Number(before ?? Number.MAX_SAFE_INTEGER))
    }
    if (this.state !== 'online' || !this.adapter.manage) throw new Error('请先连接对应的 OneBot 11 账号')
    const download = request.operation === 'download_group_file' ? new AbortController() : undefined
    const refresh = () => {
      if (this.account.blocked?.some(p => p.kind === 'group' && p.id === String(request.params?.group_id))) {
        download?.abort(new Error('此群在账号黑名单中'))
      }
    }
    const task = this.adapter.manage(request, download ? AbortSignal.any([signal, download.signal]) : signal)
    if (download) this.sends.add(refresh)
    this.outgoing.add(task)
    try { return await task } finally {
      if (download) this.sends.delete(refresh)
      this.outgoing.delete(task)
    }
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
      if (request.operation !== 'send') {
        const kind = request.operation === 'groups' ? 'group' : 'user'
        const contacts = await this.adapter.contacts!(kind, signal)
        const blocked = new Set(this.account.blocked?.filter(p => p.kind === kind).map(p => p.id))
        return contacts.filter(peer => !blocked.has(peer.id))
      }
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
        const seq = this.journal.outgoing(this.id, peer, messageId, summary, refIdx)
        if (this.account.provider === 'onebot11' && media === 'image' && file) {
          this.journal.indexPictures(seq, messageId, [{ name: '', url: '', author: this.account.appId,
            mime: nativeAttachmentMimeType(file) ?? 'image/jpeg' }])
        }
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

  private schedule(batch: Entry[], reader = false) {
    let target = batch.at(-1)!
    let { message: m, seq } = target
    if (reader) this.batches.begin(m.conversation)
    const grouped = m.kind === 'group'
    const cancel = new AbortController(), { signal } = cancel
    const chat = JSON.stringify([this.id, m.kind, m.conversation])
    let expires = m.expiresAt ?? this.adapter.expiresAt?.(m)
    const expired = () => expires !== undefined && Date.now() >= expires
    const active = () => !signal.aborted && permitted(this.account, m) && this.responds(m)
    let stage: Delivery = 'queued'
    const mentioned = () => grouped && batch.some(entry => !entry.message.optionalReply)
    const cooling = () => !mentioned() && this.cooling(m)
    let waitedSeconds = 0
    let reading = true
    const refresh = () => {
      if (signal.aborted) return
      if (grouped && reading) {
        batch = batch.filter(entry => {
          const state = this.skipped(entry.message)
          if (!state || (entry === target && permitted(this.account, m) && this.responds(m))) return true
          this.journal.mark(entry.seq, state)
          return false
        })
        if (batch.length && !batch.includes(target)) {
          target = batch.findLast(entry => !entry.message.optionalReply) ?? batch.at(-1)!
          m = target.message
          seq = target.seq
          if (stage !== 'queued') {
            for (const entry of batch) if (entry !== target) this.journal.mark(entry.seq, { mergedInto: seq })
          }
          expires = m.expiresAt ?? this.adapter.expiresAt?.(m)
        }
      }
      if (!permitted(this.account, m)) return cancel.abort('blocked')
      if (!this.responds(m)) return cancel.abort('observed')
    }
    let turnId: string | undefined
    let links: ReplyLink[] | undefined
    const toolReplies: ReplyPart[] = []
    const withToolReplies = (text = '') => toolReplies.length ? [...toolReplies.map(part => part.text), text].filter(Boolean).join('\n') : text
    const mark = (state: Delivery, detail?: string, answer?: string, rest?: string | ReplyLine[], replyId?: string | ReplyPart[]) => {
      if (stage === 'queued') {
        for (const entry of batch) {
          if (entry === target) continue
          this.journal.mark(entry.seq, !permitted(this.account, entry.message) ? 'blocked'
            : state === 'pending' ? 'pending' : state === 'running' ? { mergedInto: seq } : 'observed')
        }
      }
      this.journal.mark(seq, state, detail, withToolReplies(answer), rest, replyId ?? toolReplies[0]?.id, links, turnId)
      stage = state
      this.changed()
    }
    const stopped = () => {
      if (!active()) {
        if (signal.reason === 'blocked' || !permitted(this.account, m)) mark('blocked')
        else if ((signal.reason === 'observed' || !this.responds(m)) && stage === 'queued') mark('observed')
        else mark(stage === 'queued' ? 'pending' : 'interrupted')
      } else if (expired()) mark('expired')
      else if (stage === 'queued' && cooling()) mark('observed')
      else return false
      return true
    }
    const run = async () => {
      if (stopped()) return
      const bot = await this.bots.open(this.account.botId)
      const yolo = () => this.channelYolo ?? (bot.settings.channelYolo === true)
      if (stopped()) return
      const previous = this.journal.history(this.id, m, grouped ? 1 : bot.settings.contextTurns, bot.botId, bot.name, seq)
      const member = { botId: bot.botId, name: bot.name, duty: '' }
      let room = grouped ? groupWindow(this.journal, this.account, bot, batch, target) : undefined
      let additions: Entry[] = []
      let refreshedOwners: string | undefined
      const makeTurn = (): GroupTurn => {
        const input = additions.length ? [...batch, ...additions] : batch
        if (room && this.adapter.expand) {
          const expanded = new Map(input.filter(e => this.expanded.has(e.message)).map(e => [e.seq * 2, e.message.text]))
          for (const row of [...room.messages, ...room.updates]) row.text = expanded.get(row.seq) ?? row.text
        }
        const name = grouped ? this.account.aliases?.['group:' + m.conversation] || m.conversation : m.kind
        const provider = channelName(this.account.provider)
        const group = { id: channelTopic(this.account, m), name: `${provider} · ${name}`, host: bot.botId, members: [member], mode: 'mention' as const, announcement: '' }
        const messages = room?.messages ?? recentMessages([...previous.messages, { seq: seq * 2, botId: null, personId: channelPersonId(this.account, m), name: m.nickname || m.sender,
          text: m.text, time: m.timestamp ?? Date.now(), notice: 0, quote: previous.quote }], bot.settings)
        return { id: randomUUID(), group, member, messages, phase: 'direct', externalChannel: true,
          channelMessages: this.account.provider === 'onebot11' ? input.map(({ seq, message }) =>
            ({ seq: seq * 2, messageId: message.id, quoteId: message.quoteId })) : undefined,
          channelBatch: input.map(entry => entry.seq * 2), channelRoom: room?.channelRoom, channelProvider: this.account.provider,
          channelAppId: this.account.appId, channelOwner: ownerBatch(bot.settings.qqOwners, this.account, input) &&
            ownerBatch(this.owners ?? refreshedOwners ?? bot.settings.qqOwners, this.account, input),
          optionalReply: grouped && input.some(e => !e.message.optionalReply) ? false : m.optionalReply, expires,
          reading: room && { updates: room.updates, reactions: room.reactions, mentions: input.filter(e => !e.message.optionalReply).map(e => e.seq * 2),
            waitedSeconds, mediaSeq: room.mediaSeq } }
      }
      let silence: string | undefined
      let plannedQuote: number | null | undefined
      let turn: GroupTurn
      let memory: ChannelMemory | undefined
      let answer = !m.media?.length && m.text === '继续' ? previous.rest : ''
      if (answer) {
        reading = false
        turn = makeTurn()
        const user = turn.messages.at(-1)!, person = user.personId!
        memory = { independent: !turn.channelOwner || !!bot.settings.qqIndependentContext, continuation: true, tasks: [],
          input: { id: `group:${turn.group.id}:${user.seq}`, parentId: null, time: user.time, role: 'user', peers: [person],
            text: `【渠道：${turn.group.name}】\n${user.name} [${person}]：${m.text}` } }
      } else {
        let media = room?.media ?? m.media ?? []
        // The runtime gathers ready shared windows; the outer chat lane still owns delivery order.
        const lane = bot.settings.mode === 'cognition' && !bot.settings.qqIndependentContext ? bot.botId + ':' + chat : bot.botId
        const dispatch = (mediaFiles: string[], positions?: number[]) => this.scheduler.run(lane, signal, async waited => {
          if (stopped()) return
          // A queue wait may revoke the initial grant, never upgrade an ordinary message.
          if (waited && this.owners === undefined && ownerBatch(bot.settings.qqOwners, this.account, batch)) {
            refreshedOwners = (await this.bots.open(this.account.botId)).settings.qqOwners ?? ''
            if (stopped()) return
          }
          if (grouped) {
            const old = media
            room = groupWindow(this.journal, this.account, bot, batch, target)
            if (reader) {
              additions = this.batches.visible(m.conversation, room.updates)
              if (this.adapter.expand && groupSettings(this.account, m.conversation).images &&
                additions.some(({ message }) => (message.quoteId || message.forwards?.length) && !this.expanded.has(message))) return 'refresh' as const
              if (additions.length) Object.assign(room, groupMedia(this.account, [...batch, ...additions], room.messages, room.updates))
            }
            media = room.media
            // Release the bot slot and the old temporary files before preparing changed inputs.
            if (media.length !== old.length || media.some((item, i) => item !== old[i])) return 'refresh' as const
          }
          turn = makeTurn()
          if (positions && turn.reading && room) turn.reading.mediaSeq = positions.map(index => room!.mediaSeq[index]!)
          turnId = turn.id
          reading = false
          mark('running')
          const id = turn.id
          const replyImage = async (request: ChannelPictureRequest, toolSignal?: AbortSignal) => {
            const sending = toolSignal ? AbortSignal.any([signal, toolSignal]) : signal
            const allowed = () => !sending.aborted && this.current.has(id) && active() && !expired()
            if (!allowed()) throw new Error('渠道消息已结束')
            const peer = { kind: grouped ? 'group' as const : 'user' as const, id: m.conversation }
            return pictureAction(request, this.account, m, this.journal, this.adapter, sending, allowed, async (input, count) => {
              const receipt = await this.adapter.send!(peer, input, sending, allowed)
              const messageId = typeof receipt === 'string' ? receipt : receipt.id
              const part = { id: messageId, text: '[图片]'.repeat(count) + (input.text ? ' ' + input.text : '') }
              toolReplies.push(part)
              if (grouped) this.replied.set(m.conversation, Date.now())
              mark('running', '', '', '', [part])
              this.indexSent(seq, messageId, input, count)
              return { messageId }
            })
          }
          const chatAction = async (request: QQChatRequest, toolSignal?: AbortSignal) => {
            const sending = toolSignal ? AbortSignal.any([signal, toolSignal]) : signal
            const allowed = () => !sending.aborted && this.current.has(id) && active() && !expired()
            const { result, sent } = await this.adapter.chat!(m, request, sending, allowed)
            if (sent) {
              toolReplies.push(sent)
              if (grouped) this.replied.set(m.conversation, Date.now())
              mark('running', '', '', '', [sent])
            }
            return result
          }
          const revokeIfNeeded = (latest: string) => {
            if (!ownerBatch(latest, this.account, [...batch, ...additions])) cancel.abort()
          }
          this.current.set(id, { sender: m.sender, signal, owner: turn.channelOwner === true, revokeIfNeeded, replyImage, chat: chatAction })
          try {
            const result = await this.runner(bot, mediaFiles.length ? { ...turn, mediaFiles } : turn, signal, event => {
              if (event.stage === 'busy') mark('busy')
              else if (event.stage === 'starting' && stage === 'busy') mark('running')
            }, yolo)
            memory = result.channelMemory
            return result
          } finally { this.current.delete(turn.id) }
        })
        const prepare = async () => {
          if (this.adapter.expand && (!grouped || groupSettings(this.account, m.conversation).images)) {
            for (const { message, seq: original } of [...batch, ...additions]) {
              if ((!message.quoteId && !message.forwards?.length) || this.expanded.has(message) || !permitted(this.account, message)) continue
              await this.adapter.expand(message, signal)
              this.expanded.add(message)
              if (message.media) this.journal.indexPictures(original, message.id, message.media)
            }
            if (stopped()) return
            if (room) media = groupMedia(this.account, [...batch, ...additions], room.messages, room.updates).media
            else media = m.media ?? []
          }
          return media.length ? this.adapter.withMedia!(media, signal, dispatch) : dispatch([])
        }
        while (true) {
          const result = await prepare()
          if (!result) return
          if (result === 'refresh' || result.refresh) {
            reading = true
            continue
          }
          this.journal.record(seq, this.id, m, result.usage)
          if (stopped()) return
          if (result.error !== undefined) throw new Error('Agent failed')
          if (grouped && result.waitSeconds) {
            reading = true
            waitedSeconds += result.waitSeconds
            await pauseReply(result.waitSeconds * 1000, signal, expires)
            if (stopped()) return
            continue
          }
          // Only the completed reading owns these entries. Cancellation leaves
          // other speakers in the room buffer, with their original timestamps.
          for (const entry of this.batches.consume(m.conversation, additions)) this.journal.mark(entry.seq, { mergedInto: seq })
          silence = result.silence
          plannedQuote = result.replySeq
          answer = result.text
          break
        }
      }
      if (stopped()) return
      // The trigger still owns the delivery, permissions and memory. Only the visible quote varies.
      const quotes = new Map<number, IncomingText>()
      let initial: number | null | undefined
      if (room && !memory?.continuation && !this.groups) {
        const visible = new Set([...room.messages, ...room.updates].map(row => row.seq))
        for (const entry of [...batch, ...additions]) {
          if (visible.has(entry.seq * 2)) quotes.set(entry.seq * 2, entry.message)
        }
        if (plannedQuote !== undefined) initial = plannedQuote
        else if (new Set([...quotes.values()].map(message => message.sender)).size > 1) {
          const mentions = [...quotes].filter(([, message]) => !message.optionalReply)
          initial = mentions.length === 1 ? mentions[0]![0] : null
        }
      }
      const lines = typeof answer !== 'string' ? answer
        : room && !memory?.continuation ? groupReplyLines(answer, initial) : replyLines(answer)
      const routed: ReplyLink[] = []
      const routedGroup = quotes.size > 0 && (lines.length > 1 || lines.some(item => item.quoteSeq !== undefined) || quotes.size > 1)
      const resolveQuote = (line: ReplyLine) => {
        if (!routedGroup) return
        const key = line.quoteSeq === undefined ? seq * 2 : line.quoteSeq
        const original = key === null ? undefined : quotes.get(key)
        const quote = original && permitted(this.account, original)
          ? { seq: key!, id: original.id, personId: channelPersonId(this.account, original) } : undefined
        routed.push({ length: line.text.length, quote })
        return quote?.id ?? ''
      }
      const confirmed = (sent: string, parts?: ReplyPart[], messageId?: string) => {
        if (!routed.length || !sent) return
        const receipts = parts?.length ? parts : [{ id: messageId, text: sent }]
        links = [...toolReplies.map(part => ({ partId: part.id, length: part.text.length })),
          ...receipts.map((part, i) => ({ ...routed[i], partId: part.id, length: part.text.length }))]
      }
      const settleMemory = async (text: string) => {
        const sent = withToolReplies(text)
        if (!memory || !active() || (!sent && memory.continuation)) return
        const delivery = { memory, sent, ...(links && { attributed: attributedReply(sent, links) }) }
        try {
          const receipt = await this.scheduler.run(bot.botId, signal, () => this.runner(bot,
            { ...turn, expires: undefined, delivery }, signal, undefined, yolo))
          this.journal.record(seq, this.id, m, receipt.usage)
          this.changed()
          if (receipt.error !== undefined) throw new Error(receipt.error)
        } catch { if (active()) console.warn('[oneiron] 渠道消息记忆登记失败') }
      }
      if (!lines.length) {
        if (toolReplies.length) mark('sent')
        else mark('ignored', silence ?? (!answer ? 'empty' : bot.settings.mode === 'direct' && typeof answer === 'string' && answer.trim() === '[[PASS]]' ? 'pass' : 'control'))
        if (memory) await settleMemory('')
        return
      }
      mark('sending')
      let result: Awaited<ReturnType<TextAdapter['reply']>>
      try { result = await sendReplies(this.adapter, m, lines, signal, () => active() && !expired(), resolveQuote) }
      catch (error) {
        const partial = error instanceof DeliveryError ? error : undefined
        if (!partial?.sent && stopped()) return
        this.problem = 'send'
        if (grouped && partial?.sent) this.replied.set(m.conversation, Date.now())
        confirmed(partial?.sent ?? '', partial?.parts)
        mark('failed', partial?.message ?? this.problem, partial?.sent, '', partial?.parts)
        return settleMemory(partial?.sent ?? '')
      }
      if (!active() && !result?.sent && !result?.parts?.length && !result?.messageId) { stopped(); return }
      this.problem = undefined
      if (grouped) this.replied.set(m.conversation, Date.now())
      const sent = result?.sent ?? lines[0]!.text
      confirmed(sent, result?.parts, result?.messageId)
      mark(result?.rest ? 'more' : 'sent', '', sent, result?.restLines ?? result?.rest, result?.parts ?? result?.messageId)
      await settleMemory(sent)
    }
    const task = this.scheduler.run(chat, signal, run).catch(() => {
      if (stopped()) return
      this.problem = stage === 'sending' ? 'send' : 'agent'
      mark('failed', this.problem)
    }).catch(() => { this.problem = 'journal'; this.changed() }).finally(() => {
      this.pending.delete(task)
      if (reader) this.batches.end(m.conversation)
    })
    this.pending.set(task, { refresh, cancel })
    this.changed()
  }

  async stop() {
    this.controller.abort()
    await Promise.all([this.running, ...this.pending.keys(), Promise.allSettled(this.outgoing)])
  }
}
