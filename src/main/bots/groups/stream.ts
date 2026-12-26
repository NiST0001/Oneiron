import type { GroupActivity, GroupEvent, GroupProgress, GroupSnapshot, Speaker } from '../../../shared/desktop-protocol/bot-groups'

// One stream per active room. Roster changes and the last flush replace the entire
// speaker list. Between them retain only the new characters for each speaker.
export class GroupStream {
  private base = 0
  private timer?: NodeJS.Timeout
  private pending = new Map<string, Speaker>()
  private replace = true
  revision = 0

  constructor(private id: string, private snapshot: () => GroupSnapshot,
    private activity: () => GroupActivity, private publish?: (event: GroupEvent) => void) {}

  changed(botId?: string, delta?: GroupProgress) {
    this.revision++
    if (!this.publish) return
    if (!botId || !delta) this.replace = true
    if (!this.replace && botId && delta) {
      const row = this.pending.get(botId) ?? { botId }
      appendProgress(row, delta)
      this.pending.set(botId, row)
    }
    this.timer ??= setTimeout(() => this.flush(), 32)
  }

  // A mid-burst read may already include a prefix of the pending delta.
  snapshotRead() { if (this.timer) this.replace = true }

  finish() {
    this.revision++
    this.replace = true
    if (this.publish) this.flush()
  }

  private flush() {
    clearTimeout(this.timer)
    this.timer = undefined
    const activity = this.activity()
    const event: GroupEvent = this.replace ? { ...this.snapshot(), activity }
      : { id: this.id, revision: this.revision, base: this.base, deltas: [...this.pending.values()], activity }
    this.base = this.revision
    this.replace = false
    this.pending.clear()
    this.publish?.(event)
  }
}

export function appendProgress(row: GroupProgress, event: GroupProgress) {
  if (event.text) row.text = (row.text ?? '') + event.text
  if (event.thinking) row.thinking = (row.thinking ?? '') + event.thinking
  if (event.tool !== undefined) row.tool = event.tool
  if (event.stage !== undefined) row.stage = event.stage
}
