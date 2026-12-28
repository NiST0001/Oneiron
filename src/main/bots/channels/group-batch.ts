import type { ChannelSettings } from '../../../shared/desktop-protocol/bot-channels'
import type { Entry } from './group-window'

type Batch = {
  entries: (Entry & { arrived: number })[]
  firstMention?: number
  timer?: NodeJS.Timeout
}

// Collect only messages eligible to trigger inference. Observations already live
// in the room journal. Only the first mention replaces the original deadline.
export class GroupBatches {
  private rooms = new Map<string, Batch>()
  private reading = new Set<string>()
  constructor(private settings: (room: string) => ChannelSettings, private flush: (entries: Entry[]) => void,
    private continuations = false) {}

  private boundary(batch: Batch) {
    return this.continuations ? batch.entries.findIndex(({ message }) => message.text === '继续' && !message.media?.length) : -1
  }

  push(entry: Entry) {
    const room = entry.message.conversation, arrived = Date.now()
    const batch: Batch = this.rooms.get(room) ?? { entries: [] }
    batch.entries.push({ ...entry, arrived })
    if (batch.entries.length === 1) this.rooms.set(room, batch)
    else if (entry.message.optionalReply || batch.firstMention !== undefined) return
    if (!entry.message.optionalReply) batch.firstMention = arrived
    this.arm(room, batch)
  }

  mention(message: Entry['message']) {
    const room = message.conversation
    const batch = this.rooms.get(room)
    if (!batch) return
    const entry = batch.entries.find(e => e.message.id === message.id && e.message.sender === message.sender)
    if (!entry?.message.optionalReply) return
    // Keep journal order even if the mention event arrives after a follow-up.
    entry.message = { ...entry.message, ...message, optionalReply: false }
    entry.arrived = Date.now()
    if (batch.firstMention !== undefined) return
    batch.firstMention = entry.arrived
    this.arm(room, batch)
  }

  // Keep arrivals in one room buffer until the current reader either takes
  // them or finishes. Unread entries retain their original arrival time.
  begin(room: string) { this.reading.add(room) }

  visible(room: string, updates: { seq: number }[]) {
    const batch = this.rooms.get(room)
    if (!batch) return []
    const visible = new Set(updates.map(row => row.seq))
    const end = this.boundary(batch)
    return batch.entries.filter((e, i) => (end < 0 || i < end) && visible.has(e.seq * 2) && e.message.text !== '继续')
  }

  consume(room: string, entries: Entry[]) {
    const batch = this.rooms.get(room)
    if (!batch || !entries.length) return []
    const consumed = new Set(entries)
    const taken = batch.entries.filter(e => consumed.has(e))
    batch.entries = batch.entries.filter(e => !consumed.has(e))
    this.rearm(room, batch)
    return taken
  }

  end(room: string) {
    this.reading.delete(room)
    const batch = this.rooms.get(room)
    if (batch) this.arm(room, batch)
  }

  private arm(room: string, batch: Batch) {
    clearTimeout(batch.timer)
    if (this.reading.has(room)) return
    const settings = this.settings(room)
    const wait = batch.firstMention === undefined ? settings.mergeSeconds : settings.mentionSeconds
    const first = batch.firstMention ?? batch.entries[0]!.arrived
    const delay = first + wait * 1000 - Date.now()
    if (delay <= 0) {
      // A continuation consumes only its sender's remainder. Keep later entries for the next reader.
      const end = this.boundary(batch)
      const entries = batch.entries.splice(0, end < 0 ? batch.entries.length : end || 1)
      this.flush(entries)
      this.rearm(room, batch)
    } else batch.timer = setTimeout(() => this.arm(room, batch), Math.min(delay, 2_147_483_647))
  }

  remove(match: (entry: Entry) => boolean) {
    for (const [room, batch] of this.rooms) {
      batch.entries = batch.entries.filter(entry => !match(entry))
      this.rearm(room, batch)
    }
  }

  private rearm(room: string, batch: Batch) {
    if (!batch.entries.length) {
      clearTimeout(batch.timer)
      this.rooms.delete(room)
      return
    }
    batch.firstMention = undefined
    for (const { message, arrived } of batch.entries) {
      if (!message.optionalReply) batch.firstMention = Math.min(batch.firstMention ?? arrived, arrived)
    }
    this.arm(room, batch)
  }
}
