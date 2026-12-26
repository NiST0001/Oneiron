import { existsSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import type { Group, GroupMember, Message } from '../groups'

export class GroupStore {
  private database?: DatabaseSync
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
        CREATE INDEX IF NOT EXISTS chronology ON messages(room,seq);`)
      this.database = db
    }
    return this.database
  }

  list(): Group[] {
    if (!this.database && !existsSync(this.path)) return []
    return this.db().prepare('SELECT config FROM rooms ORDER BY rowid DESC').all().map(r => JSON.parse(String(r.config)))
  }

  room(id: string): Group {
    const row = this.db().prepare('SELECT config FROM rooms WHERE id=?').get(id)
    if (!row) throw new Error('找不到群聊')
    return JSON.parse(String(row.config))
  }

  put(group: Group) {
    this.db().prepare('INSERT INTO rooms VALUES(?,?) ON CONFLICT(id) DO UPDATE SET config=excluded.config')
      .run(group.id, JSON.stringify(group))
    return group
  }

  remove(id: string) {
    this.db().prepare('DELETE FROM rooms WHERE id=?').run(id)
  }

  page(id: string, after = 0, before?: number) {
    const messages = this.db().prepare(`SELECT * FROM messages WHERE room=? AND seq>? AND seq<?
      ORDER BY seq DESC LIMIT 81`).all(id, after, before ?? Number.MAX_SAFE_INTEGER).reverse()
    const earlier = messages.length > 80
    if (earlier) messages.shift()
    return { messages, earlier }
  }

  append(id: string, text: string, member?: GroupMember, notice = false) {
    this.db().prepare('INSERT INTO messages(room,botId,name,text,time,notice) VALUES(?,?,?,?,?,?)')
      .run(id, member?.botId ?? null, member?.name ?? '', text, Date.now(), Number(notice))
  }

  recent(id: string, turns: number) {
    return this.db().prepare(`SELECT * FROM messages WHERE room=? AND notice=0 AND seq >=
      (SELECT min(seq) FROM (SELECT seq FROM messages WHERE room=? AND botId IS NULL AND notice=0 ORDER BY seq DESC LIMIT ?))
      ORDER BY seq`).all(id, id, turns) as unknown as Message[]
  }

  close() { this.database?.close() }
}
