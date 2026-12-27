import { existsSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import type { GroupHistory } from '../../../shared/bots'
import type { Group, GroupMember, Message } from '../groups'
import { GroupUsage } from './usage'

const opening = "(botId IS NULL OR json_extract(extra, '$.memberPost') = 1)"

function message(row: Record<string, unknown>): Message {
  const { extra, ...base } = row
  return { ...base, ...(extra ? JSON.parse(String(extra)) : {}) }
}

// Keep former members' handles in the same atomic room record, off the public roster.
function unpack(config: unknown) {
  const { handles, avatar, ...group } = JSON.parse(String(config)) as Group & { handles?: [string, string][]; avatar?: string }
  return { group, handles, avatar }
}

export class GroupStore {
  private database?: DatabaseSync
  private meter?: GroupUsage
  private readonly counts = new Map<string, { last: number; unread: number }>()
  private readonly path: string

  constructor(private root: string) {
    this.path = join(root, 'groups.sqlite')
  }

  private db() {
    if (!this.database) {
      mkdirSync(this.root, { recursive: true })
      const db = new DatabaseSync(this.path)
      db.exec(`CREATE TABLE IF NOT EXISTS rooms (id TEXT PRIMARY KEY, config TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS messages (seq INTEGER PRIMARY KEY, room TEXT REFERENCES rooms(id) ON DELETE CASCADE,
          botId TEXT, name TEXT, text TEXT, time INTEGER, notice INTEGER);
        CREATE INDEX IF NOT EXISTS chronology ON messages(room,seq);
        CREATE TABLE IF NOT EXISTS group_seen(room TEXT PRIMARY KEY REFERENCES rooms(id) ON DELETE CASCADE, seq INTEGER NOT NULL);`)
      if (!db.prepare('PRAGMA table_info(messages)').all().some(row => row.name === 'extra')) {
        db.exec(`ALTER TABLE messages ADD COLUMN extra TEXT;
          INSERT OR IGNORE INTO group_seen SELECT room,max(seq) FROM messages GROUP BY room`)
      }
      db.exec('CREATE INDEX IF NOT EXISTS contributions ON messages(room,botId,seq) WHERE notice=0')
      this.database = db
    }
    return this.database
  }

  usage() { return this.meter ??= new GroupUsage(this.db()) }

  seen(id: string, seq: number) {
    this.db().prepare(`INSERT INTO group_seen VALUES(?,?) ON CONFLICT(room) DO UPDATE SET seq=max(seq,excluded.seq)`).run(id, seq)
    const cached = this.counts.get(id)
    if (cached && cached.last <= seq) cached.unread = 0
    else this.counts.delete(id)
  }

  activity(id: string) {
    const cached = this.counts.get(id)
    if (cached) return cached
    const row = this.db().prepare(`SELECT
      (SELECT coalesce(max(seq),0) FROM messages WHERE room=?) AS last,
      count(*) AS unread FROM messages WHERE room=? AND botId IS NOT NULL
      AND seq > coalesce((SELECT seq FROM group_seen WHERE room=?),0)`).get(id,id,id)!
    const counts = { last: Number(row.last), unread: Number(row.unread) }
    this.counts.set(id, counts)
    return counts
  }

  message(id: string, seq: number) {
    const row = this.db().prepare('SELECT * FROM messages WHERE room=? AND seq=?').get(id,seq)
    return row && message(row)
  }

  list(): (Group & { avatar?: string })[] {
    if (!this.database && !existsSync(this.path)) return []
    return this.db().prepare('SELECT config FROM rooms ORDER BY rowid DESC').all().map(r => {
      const { group, avatar } = unpack(r.config)
      return avatar ? { ...group, avatar } : group
    })
  }

  private saved(id: string) {
    const row = this.db().prepare('SELECT config FROM rooms WHERE id=?').get(id)
    if (!row) throw new Error('找不到群聊')
    return unpack(row.config)
  }

  room(id: string) { return this.saved(id).group }

  edit(id: string) {
    const { group, handles, avatar } = this.saved(id)
    if (handles) return { group, avatar, names: new Map(handles) }
    // Older rooms retain current names and author identities in the transcript.
    const known = new Map<string, string>()
    for (const row of this.db().prepare('SELECT botId,name FROM messages WHERE room=? AND botId IS NOT NULL ORDER BY seq').iterate(id)) {
      known.set(String(row.name), String(row.botId))
    }
    for (const m of group.members) {
      known.delete(m.name)
      known.set(m.name, m.botId)
    }
    return { group, avatar, names: known }
  }

  put(group: Group, handles: Map<string, string>, avatar?: string) {
    this.db().prepare('INSERT INTO rooms VALUES(?,?) ON CONFLICT(id) DO UPDATE SET config=excluded.config')
      .run(group.id, JSON.stringify({ ...group, avatar, handles: [...handles] }))
    return group
  }

  remove(id: string) {
    this.db().prepare('DELETE FROM rooms WHERE id=?').run(id)
    this.counts.delete(id)
    this.meter?.forget(id)
  }

  page(id: string, after = 0, before?: number) {
    const forward = after > 0 && before === undefined
    const messages = this.db().prepare(`SELECT * FROM messages WHERE room=? AND seq>? AND seq<?
      ORDER BY seq ${forward ? 'ASC' : 'DESC'} LIMIT 81`).all(id, after, before ?? Number.MAX_SAFE_INTEGER)
    const extra = messages.length > 80
    if (extra) messages.pop()
    if (!forward) messages.reverse()
    return { messages: messages.map(message), earlier: !forward && extra, more: forward && extra }
  }

  append(id: string, text: string, member?: GroupMember, notice = false, extra?: Partial<Message>) {
    const result = this.db().prepare('INSERT INTO messages(room,botId,name,text,time,notice,extra) VALUES(?,?,?,?,?,?,?)')
      .run(id, member?.botId ?? null, member?.name ?? '', text, Date.now(), Number(notice), extra ? JSON.stringify(extra) : null)
    const seq = Number(result.lastInsertRowid)
    const counts = this.counts.get(id)
    if (counts) {
      counts.last = seq
      if (member) counts.unread++
    }
    return seq
  }

  recent(id: string, turns: number, through = Number.MAX_SAFE_INTEGER) {
    return this.db().prepare(`SELECT * FROM messages WHERE room=? AND notice=0 AND seq<=? AND seq >=
      (SELECT min(seq) FROM (SELECT seq FROM messages WHERE room=? AND notice=0
        AND ${opening} AND seq<=? ORDER BY seq DESC LIMIT ?))
      ORDER BY seq`).all(id, through, id, through, turns).map(message)
  }

  // Resolve a contribution to its topic, then include the other speakers who
  // followed it. Membership is read from the same snapshot as the room name.
  participated(botId: string, turns: number, except?: string): GroupHistory[] {
    if (!this.database && !existsSync(this.path)) return []
    const db = this.db()
    const rooms = db.prepare(`SELECT id,json_extract(config,'$.name') AS name FROM rooms
      WHERE id<>? AND EXISTS (SELECT 1 FROM json_each(config,'$.members') WHERE json_extract(value,'$.botId')=?)`)
      .all(except ?? '', botId)
    if (!rooms.length) return []
    const lookup = db.prepare(`SELECT seq FROM messages WHERE room=? AND notice=0 AND ${opening}
      AND seq<=? ORDER BY seq DESC LIMIT 1`)
    const contributions = db.prepare('SELECT seq FROM messages WHERE room=? AND botId=? AND notice=0 ORDER BY seq DESC')
    const topics: { id: string; name: string; seq: number }[] = []
    for (const room of rooms) {
      const id = String(room.id)
      let before = Infinity, count = 0
      for (const row of contributions.iterate(id, botId)) {
        if (Number(row.seq) >= before) continue
        const start = lookup.get(id, row.seq!)
        if (!start) break
        before = Number(start.seq)
        topics.push({ id, name: String(room.name), seq: before })
        if (++count >= turns) break
      }
    }
    const rows = db.prepare(`SELECT * FROM messages WHERE room=? AND notice=0 AND seq>=?
      AND seq < coalesce((SELECT min(seq) FROM messages WHERE room=? AND notice=0 AND seq>? AND ${opening}),9223372036854775807)
      ORDER BY seq`)
    return topics.sort((a,b) => b.seq - a.seq).slice(0, turns).reverse().map(({ id, name, seq }) =>
      ({ id, name, messages: rows.all(id, seq, id, seq).map(message) }))
  }

  close() { this.database?.close() }
}
