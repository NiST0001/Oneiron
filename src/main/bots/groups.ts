import { randomUUID } from 'node:crypto'
import type { Bot } from '../../shared/bots'
import { startDiscussion } from './groups/discussion'
import { mentions } from './groups/mentions'
import { GroupStore } from './groups/store'

export { mentions }
export type GroupMode = 'free' | 'host' | 'mention'
export interface GroupMember { botId: string; name: string; duty: string }
export interface Group {
  id: string; name: string; announcement: string; mode: GroupMode; host: string; members: GroupMember[]
}
export interface Message { seq: number; botId: string | null; name: string; text: string; time: number; notice: number }
export interface GroupTurn {
  id: string; group: Group; member: GroupMember; messages: Message[]
  phase: 'direct' | 'discuss' | 'assign' | 'work' | 'summary'
}
export type GroupRunner = (bot: Bot, turn: GroupTurn, signal: AbortSignal) => Promise<{ text: string; warning?: string }>
type Directory = Pick<Bot, 'botId' | 'name' | 'status'>[]

export class BotGroups {
  private readonly store: GroupStore
  private readonly runs = new Map<string, ReturnType<typeof startDiscussion>>()
  private readonly errors = new Map<string, string>()

  constructor(root: string, private open: (id: string) => Promise<Bot>, private reply: GroupRunner) {
    this.store = new GroupStore(root)
  }

  list() { return this.store.list() }

  save(input: Group, directory: Directory) {
    if (!input.name.trim()) throw new Error('请填写群名')
    const previous = input.id ? this.store.room(input.id) : undefined
    const active = new Map(directory.filter(b => b.status === 'active').map(b => [b.botId, b.name]))
    const handles = new Map(previous?.members.map(m => [m.botId, m.name]))
    const names = new Set(['everyone', '全体'])
    const members = input.members.map(({ botId, duty }) => {
      const name = handles.get(botId) ?? active.get(botId)
      if (!name || !active.has(botId)) throw new Error('请移除已归档或已删除的成员')
      let handle = name
      for (let n = 2; names.has(handle); n++) handle = `${name}#${n}`
      names.add(handle)
      return { botId, name: handle, duty: duty.trim() }
    })
    const ids = new Set(members.map(m => m.botId))
    if (ids.size !== members.length) throw new Error('群成员重复')
    const host = ids.has(input.host) ? input.host : members[0]?.botId ?? ''
    const group = this.store.put({ id: previous?.id ?? randomUUID(), name: input.name.trim(), announcement: input.announcement.trim(),
      members, host, mode: input.mode })
    this.runs.get(group.id)?.retainMembers(ids)
    return group
  }

  mode(id: string, mode: GroupMode) { return this.store.put({ ...this.store.room(id), mode }) }

  remove(id: string) {
    if (this.runs.has(id)) throw new Error('请先结束本轮讨论')
    this.store.remove(id)
    this.errors.delete(id)
  }

  read(id: string, after = 0, before?: number) {
    const group = this.store.room(id), run = this.runs.get(id)
    return { group, ...this.store.page(id, after, before), speaker: run?.speaker, runningMode: run?.mode, problem: this.errors.get(id) }
  }

  send(id: string, raw: string) {
    const group = this.store.room(id), text = raw.trim()
    if (this.runs.has(id)) throw new Error('本群还有成员在发言')
    if (!text) throw new Error('请输入消息')
    const targets = mentions(text, group.members)
    this.errors.delete(id)
    this.store.append(id, text)
    if (!group.members.length || (!targets.length && group.mode === 'mention')) return
    const run = startDiscussion(group, targets, this.store, this.open, this.reply)
    this.runs.set(id, run)
    run.done = run.done.catch(error => { this.errors.set(id, String(error)) })
      .finally(() => this.runs.delete(id))
  }

  stop(id: string) { this.runs.get(id)?.controller.abort() }
  retire() { for (const run of this.runs.values()) run.controller.abort() }
  async shutdown() {
    this.retire()
    await Promise.all([...this.runs.values()].map(run => run.done))
    this.store.close()
  }
}
