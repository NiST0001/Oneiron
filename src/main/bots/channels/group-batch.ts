import type { ChannelSettings } from '../../../shared/desktop-protocol/bot-channels'
import type { Entry } from './group-window'

type Batch = { entries: (Entry & { arrived: number })[]; timer?: NodeJS.Timeout }

// Collect only messages eligible to trigger inference. Observations already live
// in the room journal. A direct mention closes the current batch immediately.
export class GroupBatches {
  private rooms = new Map<string, Batch>()
  constructor(private settings: (room: string) => ChannelSettings, private flush: (entries: Entry[]) => void) {}

  push(entry: Entry) {
    const room = entry.message.conversation
    const batch: Batch = this.rooms.get(room) ?? { entries: [] }
    batch.entries.push({ ...entry, arrived: Date.now() })
    this.rooms.set(room, batch)
    this.arm(room, batch)
  }

  mention(message: Entry['message']) {
    const room = message.conversation
    const batch = this.rooms.get(room)
    if (!batch) return
    const index = batch.entries.findIndex(e => e.message.id === message.id && e.message.sender === message.sender)
    if (index < 0) return
    const ready = batch.entries.splice(0, index + 1)
    const last = ready.at(-1)!
    last.message = { ...last.message, ...message, optionalReply: false }
    clearTimeout(batch.timer)
    if (!batch.entries.length) this.rooms.delete(room)
    this.flush(ready)
    if (batch.entries.length) this.arm(room, batch)
  }

  private arm(room: string, batch: Batch) {
    clearTimeout(batch.timer)
    const settings = this.settings(room), last = batch.entries.at(-1)!
    const delay = Math.min(last.arrived + settings.mergeSeconds * 1000,
      batch.entries[0]!.arrived + settings.maxSeconds * 1000) - Date.now()
    if (!last.message.optionalReply || delay <= 0) {
      this.rooms.delete(room)
      this.flush(batch.entries)
    } else batch.timer = setTimeout(() => this.arm(room, batch), Math.min(delay, 2_147_483_647))
  }

  remove(match: (entry: Entry) => boolean) {
    for (const [room, batch] of this.rooms) {
      batch.entries = batch.entries.filter(entry => !match(entry))
      if (!batch.entries.length) {
        clearTimeout(batch.timer)
        this.rooms.delete(room)
      } else this.arm(room, batch)
    }
  }
}
