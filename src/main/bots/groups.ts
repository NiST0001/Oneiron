import { randomUUID } from 'node:crypto'
import { rm } from 'node:fs/promises'
import { nativeAttachmentMimeType } from '../../shared/desktop-protocol/native-attachments'
import type { Bot } from '../../shared/bots'
import { startDiscussion } from './groups/discussion'
import { parseMentions } from './groups/mentions'
import { GroupStore } from './groups/store'
import { withAttachments, removeAttachments } from './groups/attachments'
import { GroupStream } from './groups/stream'
import type { Group, GroupMember, GroupMode, GroupTurn as ProtocolTurn, GroupProgress,
  GroupAttachment, GroupEvent, GroupForm, GroupSnapshot, GroupUsagePage, MemberRequest, Message as ProtocolMessage } from '../../shared/desktop-protocol/bot-groups'

export { mentions } from './groups/mentions'
export type { Group, GroupMember, GroupMode, GroupProgress } from '../../shared/desktop-protocol/bot-groups'
export type Message = ProtocolMessage & { personId?: string }
// Private handoff from inference to the delivery receipt. Never part of the public transcript.
export interface ChannelMemory {
  participation?: import('./evolution/social').Participation
  participationOnly?: boolean
  independent: boolean
  continuation?: boolean
  window?: { first: number; keys: string[] }
  input: import('../../shared/bots').BotTurnEntry
  evidence?: import('./feedback/memory-evidence').Evidence[]
  tasks: string[]
  source?: { understanding?: string; decision: string }
  memories?: import('../../shared/bots').Fact[]
}
export type GroupTurn = Omit<ProtocolTurn, 'messages'> & {
  reading?: { reactions?: ReturnType<import('./channels/journal').ChannelJournal['recentReactions']>; updates: Message[]; waitedSeconds: number; mentions: number[]; mediaSeq?: number[] }
  channelMessages?: { seq: number; messageId: string; quoteId?: string }[]
  messages: Message[]; channelBatch?: number[]; delivery?: { memory: ChannelMemory; sent: string; attributed?: string }
}
export type GroupRunner = (bot: Bot, turn: GroupTurn, signal: AbortSignal, progress?: (event: GroupProgress) => void, groupYolo?: () => boolean) =>
  Promise<{ text: string; silence?: 'pass' | 'empty' | 'control' | 'tools'; replySeq?: number | null; refresh?: boolean; waitSeconds?: number; channelMemory?: ChannelMemory; continueDiscussion?: boolean; warning?: string; error?: string; usage?: { tokens: number; cost?: number; partial?: boolean } }>
type Directory = Pick<Bot, 'botId' | 'name' | 'status'>[]

type PendingPost = { text: string; quote?: Message['quote']; attachments?: GroupAttachment[]; batch?: string }

export class BotGroups {
  private readonly queues = new Map<string, PendingPost[]>()
  private retired = false
  private readonly store: GroupStore
  private readonly runs = new Map<string, ReturnType<typeof startDiscussion>>()
  private readonly yolo = new Set<string>()
  private readonly errors = new Map<string, string>()

  private readonly streams = new Map<string, GroupStream>()

  constructor(private root: string, private open: (id: string) => Promise<Bot>, private reply: GroupRunner,
    private publish?: (snapshot: GroupEvent) => void) {
    this.store = new GroupStore(root)
  }

  list() { return this.store.list() }
  room(id: string) { return this.store.room(id) }
  seen(id: string, seq: number) { this.store.seen(id, seq) }
  activity(id: string) {
    const run = this.runs.get(id)
    return { id, revision: this.streams.get(id)?.revision ?? 0, running: !!run,
      ...(run && { speaking: run.speaking }), ...this.store.activity(id) }
  }

  private live(id: string): GroupSnapshot {
    const run = this.runs.get(id)
    const queue = this.queues.get(id), first = queue?.[0]
    return { id, revision: this.streams.get(id)?.revision ?? 0, speakers: run?.speakers ?? [],
      ...(first && { queued: { count: queue.length, next: first.text || first.attachments?.[0]?.name || '' } }),
      runningMode: run?.mode, problem: this.errors.get(id) }
  }

  save(input: GroupForm, directory: Directory) {
    if (!input.name.trim()) throw new Error('请填写群名')
    const previous = input.id ? this.store.edit(input.id) : undefined
    const names = previous?.names ?? new Map<string, string>()
    const avatar = input.avatarPng === undefined ? previous?.avatar
      : input.avatarPng === null ? undefined : Buffer.from(input.avatarPng).toString('base64')
    const active = new Map(directory.filter(b => b.status === 'active').map(b => [b.botId, b.name]))
    const handles = new Map([...names].map(([name, id]) => [id, name]))
    const members = input.members.map(({ botId, duty }) => {
      const name = active.get(botId)
      if (!name) throw new Error('请移除已归档或已删除的成员')
      let handle = handles.get(botId)
      if (!handle) {
        handle = name
        for (let n = 2; handle === 'everyone' || handle === '全体' || names.has(handle); n++) handle = `${name}#${n}`
        names.set(handle, botId)
      }
      return { botId, name: handle, duty: duty.trim() }
    })
    const ids = new Set(members.map(m => m.botId))
    if (ids.size !== members.length) throw new Error('群成员重复')
    const host = ids.has(input.host) ? input.host : members[0]?.botId ?? ''
    const budget = Number(input.budget ?? 0)
    if (!Number.isFinite(budget) || budget < 0) throw new Error('请填写有效的群预算')
    const group = this.store.put({ id: input.id || randomUUID(), name: input.name.trim(), announcement: input.announcement.trim(),
      members, host, mode: input.mode,
      ...(input.parallel != null && { parallel: Math.max(1, Math.min(8, input.parallel)) }),
      ...(input.rounds != null && { rounds: Math.max(0, Math.min(8, input.rounds)) }),
      ...(input.budget != null && { budget }) }, names, avatar)
    this.runs.get(group.id)?.retainMembers(ids)
    return group
  }

  recentGroups(botId: string, turns: number, except?: string) {
    return this.store.participated(botId, turns, except)
  }

  memberRequest(botId: string, request: MemberRequest, turnId?: string, signal?: AbortSignal) {
    if (request.operation === 'list') {
      return this.list().flatMap(({ id, name, mode, members }) => {
        const self = members.find(m => m.botId === botId)
        return self ? [{ groupId: id, name, mode, self, members, running: this.runs.has(id) }] : []
      })
    }
    const id = request.groupId
    const group = this.room(id)
    const self = group.members.find(m => m.botId === botId)
    if (!self) return { error: '你不在该群聊中，请用 list 核对群聊。' }
    if (request.operation === 'send') return this.post(group, self, request, turnId, signal)
    const { messages, earlier, more } = this.store.page(id, request.after, request.before)
    return { groupId: id, name: group.name, mode: group.mode, announcement: group.announcement, host: group.host,
      members: group.members, self, running: this.runs.has(id), earlier, more,
      messages: messages.map(({ seq, name, botId, time, text, notice, quote, attachments }) => ({
        seq, name: name || (notice ? '系统' : '用户'), botId, time, text, notice, quote,
        attachments: attachments?.map(({ name, kind }) => ({ name, kind }))
      })) }
  }

  setYolo(id: string, enabled: boolean) {
    this.store.room(id)
    if (enabled) this.yolo.add(id)
    else this.yolo.delete(id)
  }

  mode(id: string, mode: GroupMode) {
    const { group, names, avatar } = this.store.edit(id)
    return this.store.put({ ...group, mode }, names, avatar)
  }

  async remove(id: string) {
    if (this.runs.has(id)) throw new Error('请先结束本轮讨论')
    this.store.room(id)
    this.store.remove(id)
    this.queues.delete(id)
    this.yolo.delete(id)
    this.streams.delete(id)
    this.errors.delete(id)
    try { await removeAttachments(this.root, id) }
    catch (error) { return String(error) }
  }

  read(id: string, after = 0, before?: number, details: boolean | GroupUsagePage = true) {
    this.streams.get(id)?.snapshotRead()
    return { group: this.store.room(id), yolo: this.yolo.has(id), ...this.store.page(id, after, before), ...this.live(id),
      activity: this.activity(id), usage: this.store.usage().summary(id, details) }
  }

  private quote(id: string, seq?: number) {
    if (!seq) return
    const quoted = this.store.message(id, seq)
    if (quoted) return { seq, name: quoted.name, text: quoted.text || quoted.attachments?.map(a => a.name).join('、') || '' }
  }

  private post(group: Group, self: GroupMember, request: Extract<MemberRequest, { operation: 'send' }>,
    turnId?: string, signal?: AbortSignal) {
    const { id } = group
    const text = request.text?.trim() ?? '', images = request.images
    if (!text && !images?.length) return { error: '请输入消息或选择图片' }
    const busy = '本群还有成员在发言，消息未发送。'
    if (!turnId && this.runs.has(id)) return { error: busy }
    const quote = this.quote(id, request.quote)
    if (request.quote && !quote) return { error: '找不到引用消息，消息未发送。' }
    const publish = (room: Group, sender: GroupMember, attachments?: GroupAttachment[]) => {
      signal?.throwIfAborted()
      if (turnId) {
        // This is part of the original topic. Only the final reply drives handoffs.
        const turn = this.runs.get(id)?.activeTurn(sender.botId, turnId)
        if (!turn || !attachments?.length) throw new Error('本次群聊发言已结束')
        const seq = this.store.append(id, text, sender, false, { round: turn.round, quote, attachments })
        this.stream(id).changed()
        return { groupId: id, seq, sender: sender.name, invited: [] }
      }
      if (this.runs.has(id)) throw new Error(busy)
      const { directed, targets } = parseMentions(text, room.members)
      const invited = targets.filter(m => m.botId !== sender.botId)
      const seq = this.store.append(id, text, sender, false, { memberPost: true, quote, attachments })
      this.errors.delete(id)
      if (invited.length) this.start(room, { direct: invited }, undefined, seq)
      else this.stream(id).finish()
      return { groupId: id, seq, sender: sender.name, invited: invited.map(m => m.name),
        ...(directed && !invited.length && { notice: '消息已发送，未点名到其他成员。' }) }
    }
    if (!images?.length) return publish(group, self)
    if (images.some(path => !nativeAttachmentMimeType(path))) return { error: '请选择图片文件' }
    return withAttachments(this.root, id, images, attachments => {
      if (attachments.some(file => file.kind !== 'image')) throw new Error('请选择图片文件')
      const room = this.room(id)
      const member = room.members.find(m => m.botId === self.botId)
      if (!member) throw new Error('你已退出该群聊')
      return publish(room, member, attachments)
    })
  }

  send(id: string, raw: string, paths?: string[], quoteSeq?: number, current?: () => void, queue = false) {
    this.store.room(id)
    const text = raw.trim()
    if (!queue && this.runs.has(id)) throw new Error('本群还有成员在发言')
    if (!text && !paths?.length) throw new Error('请输入消息')
    const quote = this.quote(id, quoteSeq)
    if (quoteSeq && !quote) throw new Error('找不到引用消息')
    const submit = (attachments?: GroupAttachment[], batch?: string) => {
      current?.()
      const group = this.store.room(id)
      const post = { text, quote, attachments, batch }
      if (!this.runs.has(id)) return this.dispatch(group, post)
      if (!queue) throw new Error('本群还有成员在发言')
      const pending = this.queues.get(id) ?? []
      pending.push(post)
      this.queues.set(id, pending)
      this.stream(id).changed()
    }
    return paths?.length ? withAttachments(this.root, id, paths, submit) : submit()
  }

  private dispatch(group: Group, { text, quote, attachments }: PendingPost) {
    const { id } = group
    const { targets, directed } = parseMentions(text, group.members)
    const seq = this.store.append(id, text, undefined, false, attachments || quote ? { attachments, quote } : undefined)
    this.errors.delete(id)
    if (!group.members.length) return
    if (!targets.length && directed) return '群聊已保存消息，未匹配到点名成员。'
    if (!targets.length && group.mode === 'mention') return
    this.start(group, targets, undefined, seq)
  }

  private advance(id: string) {
    const queue = this.queues.get(id)
    if (!queue || this.retired) return
    // A note without a recipient completes synchronously.
    while (queue.length && !this.runs.has(id)) {
      const notice = this.dispatch(this.store.room(id), queue[0]!)
      queue.shift()
      if (notice) this.errors.set(id, notice)
    }
    if (!queue.length) this.queues.delete(id)
  }

  retry(id: string, seq: number) {
    if (this.runs.has(id)) throw new Error('本群还有成员在发言')
    const group = this.store.room(id), message = this.store.message(id, seq)
    if (!message?.retry || !group.members.some(m => m.botId === message.botId)) throw new Error('请选择仍在群内的成员重试')
    this.errors.delete(id)
    this.start(group, [], message)
  }

  private stream(id: string) {
    let stream = this.streams.get(id)
    if (!stream) {
      stream = new GroupStream(id, () => this.live(id), () => this.activity(id), this.publish)
      this.streams.set(id, stream)
    }
    return stream
  }

  private start(group: Group, targets: import('./groups/schedule').Targets, retry?: Message, userSeq?: number) {
    const { id } = group
    const stream = this.stream(id)
    const reply: GroupRunner = (bot, turn, signal, progress) =>
      this.reply(bot, turn, signal, progress, () => this.yolo.has(id))
    const run = startDiscussion(group, targets, this.store, this.open, reply, stream.changed.bind(stream), retry, userSeq)
    this.runs.set(id, run)
    run.done = run.done.catch(error => { this.errors.set(id, String(error)) })
      .finally(() => {
        this.runs.delete(id)
        try { this.advance(id) }
        catch (error) { this.errors.set(id, String(error)) }
        stream.finish()
      })
  }

  stop(id: string) { this.runs.get(id)?.controller.abort() }
  retire() {
    this.retired = true
    for (const run of this.runs.values()) run.controller.abort()
  }
  async shutdown() {
    this.retire()
    await Promise.all([...this.runs.values()].map(run => run.done))
    this.store.close()
    for (const queue of this.queues.values()) for (const { batch } of queue) {
      if (batch) await rm(batch, { recursive: true, force: true })
    }
    this.queues.clear()
  }
}
