import type { ChannelJournal } from './journal'

export interface QQGroup {
  joined: boolean
  scope?: 'all' | 'only_mention' | 'mention_and_context'
  proactive?: boolean
  member?: string
  role?: string
  time?: number
}

export interface BotState {
  member_openid?: string
  recv_msg_setting?: QQGroup['scope']
  allow_proactive_msg?: boolean
  member_role?: string
}

export function groupState(data: BotState): QQGroup {
  return { joined: true,
    ...(data.recv_msg_setting && { scope: data.recv_msg_setting }),
    ...(typeof data.allow_proactive_msg === 'boolean' && { proactive: data.allow_proactive_msg }),
    ...(data.member_openid && { member: data.member_openid }),
    ...(data.member_role && { role: data.member_role }) }
}

export function groupEvent(event: string, data: BotState & { timestamp?: number }) {
  switch (event) {
    case 'GROUP_ADD_ROBOT':
    case 'GROUP_DEL_ROBOT':
    case 'GROUP_BOT_RECV_SCOPE_CHANGE':
    case 'GROUP_BOT_PROACTIVE_MSG_CHANGE':
      return { ...groupState(data), joined: event !== 'GROUP_DEL_ROBOT', time: Number(data.timestamp) || undefined }
  }
}

// Each login owns its in-flight lookups. A gateway event supersedes an older HTTP snapshot.
export class QQGroups {
  readonly rooms: Map<string, QQGroup>
  private pending = new Map<string, { task: Promise<QQGroup>; changes: Partial<QQGroup> }>()

  constructor(private journal: ChannelJournal, private id: string, private changed: (revokedRoom?: string) => void) {
    this.rooms = journal.qqGroups(id)
  }

  update(room: string, patch: QQGroup, reset = false) {
    const old = this.rooms.get(room)
    // Only a join event or a fresh bot_state can restore a departed membership.
    if (!reset && patch.joined && old?.joined === false) return false
    if (patch.time && old?.time && patch.time < old.time) return false
    const inFlight = this.pending.get(room)
    if (reset || !patch.joined) this.pending.delete(room)
    else if (inFlight) Object.assign(inFlight.changes, patch)
    this.save(room, reset || !patch.joined ? patch : { ...old, ...patch }, reset || !patch.joined || patch.proactive === false)
    return true
  }

  private save(room: string, next: QQGroup, revoked: boolean) {
    this.journal.saveQQGroup(this.id, room, next)
    this.rooms.set(room, next)
    this.changed(revoked ? room : undefined)
  }

  lookup(room: string, read: () => Promise<QQGroup>) {
    const pending = this.pending.get(room)
    if (pending) return pending.task
    const changes: Partial<QQGroup> = {}
    const task = read().then(state => {
      if (this.pending.get(room)?.task !== task) throw new Error('群成员资格已变更，请重新查询')
      const old = this.rooms.get(room)
      const next = { ...(old?.joined && old), ...state, ...changes }
      this.save(room, next, !next.joined || next.proactive !== true)
      return next
    }).finally(() => {
      if (this.pending.get(room)?.task === task) this.pending.delete(room)
    })
    this.pending.set(room, { task, changes })
    return task
  }
}
