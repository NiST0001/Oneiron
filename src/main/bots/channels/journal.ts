import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { DatabaseSync, type StatementSync } from 'node:sqlite'
import { writeAtomicJson } from '../../atomic-json-file'
import type { Bot, GroupHistory } from '../../../shared/bots'
import type { GroupRunner, Message } from '../groups'
import type { IncomingText, Peer, ReplyPart } from './adapter'
import { GroupJournal } from './journal/groups'

export type Delivery = 'queued' | 'busy' | 'running' | 'sending' | 'sent' | 'more' | 'ignored' | 'observed' | 'merged' | 'failed' | 'blocked' | 'expired' | 'pending' | 'interrupted'
type Usage = Awaited<ReturnType<GroupRunner>>['usage']
function dialogue(row: Record<string, unknown>, botId: string, name: string): Message[] {
  const seq = Number(row.seq) * 2, time = Number(row.time)
  if (row.state === 'outbound') return [{ seq, time, botId, name, text: String(row.answer), notice: 0, memberPost: true }]
  return [
    { seq, time, botId: null, name: String(row.name || row.sender), text: String(row.body), notice: 0 },
    { seq: seq + 1, time, botId, name, text: String(row.answer), notice: 0 }
  ]
}

const active = "'queued','busy','running','sending'"

// Commit the incoming identity before dispatch. Only queued rows are known to
// have never crossed the runtime boundary; other interrupted work is read-only.
export class ChannelJournal extends GroupJournal {
  private db?: DatabaseSync
  private statements = new Map<string, StatementSync>()
  constructor(private root: string) { super() }

  private open() {
    if (this.db) return this.db
    const db = new DatabaseSync(join(this.root, 'channels.sqlite'))
    db.exec(`CREATE TABLE IF NOT EXISTS delivery (
      seq INTEGER PRIMARY KEY, account TEXT, kind TEXT, room TEXT, sender TEXT, message TEXT,
      time INTEGER, name TEXT, body TEXT, answer TEXT DEFAULT '', rest TEXT DEFAULT '',
      state TEXT, detail TEXT DEFAULT '', quoteId TEXT, replyId TEXT, UNIQUE(account, kind, room, sender, message));
      CREATE TABLE IF NOT EXISTS reply_part (
        deliverySeq INTEGER REFERENCES delivery(seq) ON DELETE CASCADE, partId TEXT, partText TEXT,
        PRIMARY KEY(deliverySeq,partId));
      CREATE INDEX IF NOT EXISTS reply_part_id ON reply_part(partId,deliverySeq);
      CREATE TABLE IF NOT EXISTS group_read (
        account TEXT, room TEXT, seq INTEGER REFERENCES delivery(seq) ON DELETE CASCADE, PRIMARY KEY(account,room));
      CREATE INDEX IF NOT EXISTS group_history ON delivery(account,room,seq) WHERE kind='group';
      CREATE TRIGGER IF NOT EXISTS retain_group_read BEFORE DELETE ON delivery
        WHEN OLD.kind='group' AND EXISTS (SELECT 1 FROM group_read WHERE account=OLD.account AND room=OLD.room AND seq=OLD.seq)
        BEGIN
          UPDATE group_read SET seq=coalesce((SELECT max(seq) FROM delivery WHERE account=OLD.account
            AND kind='group' AND room=OLD.room AND seq<OLD.seq AND state IN (${active})), OLD.seq)
            WHERE account=OLD.account AND room=OLD.room;
        END;
      CREATE INDEX IF NOT EXISTS conversation ON delivery(account,kind,room,sender,seq);
      CREATE INDEX IF NOT EXISTS activity ON delivery(account,seq);
      CREATE INDEX IF NOT EXISTS delivered_time ON delivery(account,time DESC,seq DESC) WHERE answer<>'';
      CREATE INDEX IF NOT EXISTS pending_channel ON delivery(account,seq) WHERE state='pending';
      CREATE TABLE IF NOT EXISTS pending_media (
        seq INTEGER PRIMARY KEY REFERENCES delivery(seq) ON DELETE CASCADE, media TEXT);
      CREATE TABLE IF NOT EXISTS channel_usage (
        seq INTEGER PRIMARY KEY REFERENCES delivery(seq) ON DELETE CASCADE, tokens INTEGER, cost REAL, partial INTEGER);
      UPDATE delivery SET state=CASE WHEN state='queued' THEN 'pending' ELSE 'interrupted' END WHERE state IN (${active})`)
    const columns = db.prepare('PRAGMA table_info(delivery)').all()
    for (const key of ['quoteId', 'replyId']) {
      if (!columns.some(c => c.name === key)) db.exec(`ALTER TABLE delivery ADD COLUMN ${key} TEXT`)
    }
    db.exec(`CREATE INDEX IF NOT EXISTS group_message ON delivery(account,room,message) WHERE kind='group';
      CREATE INDEX IF NOT EXISTS group_reply ON delivery(account,room,replyId) WHERE kind='group' AND replyId IS NOT NULL`)
    this.db = db
    return db
  }

  protected statement(sql: string) {
    let query = this.statements.get(sql)
    if (!query) { query = this.open().prepare(sql); this.statements.set(sql, query) }
    return query
  }

  receive(account: string, m: IncomingText, observed = false) {
    const result = this.statement(`INSERT OR IGNORE INTO delivery(account,kind,room,sender,message,time,name,body,state,quoteId)
      VALUES(?,?,?,?,?,?,?,?,?,?)`).run(account, m.kind, m.conversation, m.sender, m.id,
        m.timestamp ?? Date.now(), m.nickname ?? '', m.text, observed ? 'observed' : 'queued', m.quoteId ?? null)
    if (!result.changes) return
    const seq = Number(result.lastInsertRowid)
    if (!observed && (m.media?.length || m.optionalReply || m.channelId)) {
      this.statement('INSERT INTO pending_media VALUES(?,?)').run(seq, JSON.stringify({ media: m.media, optionalReply: m.optionalReply, channelId: m.channelId }))
    }
    return seq
  }

  outgoing(account: string, peer: Peer, messageId: string, text: string) {
    const group = peer.kind === 'group'
    this.statement(`INSERT INTO delivery(account,kind,room,sender,message,time,name,body,state,answer)
      VALUES(?,?,?,?,?,?,'','','outbound',?)`).run(account, group ? 'group' : 'direct', peer.id,
        group ? '' : peer.id, 'out:' + messageId, Date.now(), text)
  }

  retry(account: string, seq: number) {
    const row = this.statement(`UPDATE delivery SET state='queued' WHERE account=? AND seq=? AND state='pending'
      RETURNING message AS id,kind,room AS conversation,sender,time AS timestamp,body AS text,name AS nickname,quoteId`).get(account, seq)
    if (!row) throw new Error('消息已处理')
    const pending = this.statement('SELECT media FROM pending_media WHERE seq=?').get(seq)
    const message = row as unknown as IncomingText
    if (!message.quoteId) delete message.quoteId
    if (!message.nickname) delete message.nickname
    if (pending) {
      const data = JSON.parse(String(pending.media))
      message.media = Array.isArray(data) ? data : data.media
      message.optionalReply = data.optionalReply
      message.channelId = data.channelId
    }
    return message
  }

  mark(seq: number, state: Delivery, detail = '', answer = '', rest = '', replyId?: string | ReplyPart[]) {
    if (state !== 'pending' && state !== 'queued') this.statement('DELETE FROM pending_media WHERE seq=?').run(seq)
    this.statement('UPDATE delivery SET state=?, detail=?, answer=?, rest=?, replyId=? WHERE seq=?')
      .run(state, detail, answer, rest, typeof replyId === 'string' ? replyId : replyId?.[0]?.id ?? null, seq)
    if (Array.isArray(replyId)) {
      this.statement(`INSERT INTO reply_part SELECT ?,value->>'id',value->>'text' FROM json_each(?)`)
        .run(seq, JSON.stringify(replyId))
    }
  }

  record(seq: number, usage: Usage) {
    if (usage) this.statement('INSERT INTO channel_usage VALUES(?,?,?,?)').run(seq, usage.tokens, usage.cost ?? null, Number(!!usage.partial))
  }

  history(account: string, m: IncomingText, turns: number, botId: string, name: string) {
    const rows = this.statement(`SELECT seq,time,sender,name,body,answer,rest,state FROM delivery
      WHERE account=? AND kind=? AND room=? AND sender=? AND answer<>'' ORDER BY seq DESC LIMIT ?`)
      .all(account, m.kind, m.conversation, m.sender, turns)
    const rest = String(rows[0]?.rest ?? '')
    return { messages: rows.reverse().flatMap(row => dialogue(row, botId, name)), rest }
  }

  recentQQ(accounts: string[], bot: Pick<Bot, 'botId' | 'name' | 'settings'>): GroupHistory[] {
    const rows = this.statement(`SELECT account,seq,time,kind,room,sender,name,body,answer,state FROM delivery
      WHERE account IN (SELECT value FROM json_each(?)) AND answer<>'' ORDER BY time DESC,seq DESC LIMIT ?`)
      .all(JSON.stringify(accounts), bot.settings.contextTurns)
    return rows.reverse().map(row => {
      const [, provider, appId] = JSON.parse(String(row.account))
      const name = provider !== 'qq' ? (provider === 'llbot' ? 'Satori ' : 'OneBot 12 ') + appId + (row.kind === 'group' ? ' 群 ' : ' 私聊 ') + row.room
        : row.kind === 'group' ? 'QQ 群聊' : 'QQ 私聊'
      const id = JSON.stringify([provider, appId, row.kind, row.room, row.sender])
      return { id, name, source: name, messages: dialogue(row, bot.botId, bot.name) }
    })
  }

  activity(account: string) {
    return this.statement(`SELECT seq,time,kind,room,sender,name,state,detail,tokens,cost,partial FROM delivery
      LEFT JOIN channel_usage USING(seq) WHERE account=? ORDER BY seq DESC LIMIT 20`).all(account)
  }

  pending(account: string) {
    return this.statement(`SELECT seq,time,kind,room,sender FROM delivery WHERE account=? AND state='pending' ORDER BY seq`).all(account)
  }

  async export(account: string, directory: string) {
    const file = join(directory, `oneiron-channel-${randomUUID()}.json`)
    const messages = this.statement(`SELECT * FROM delivery LEFT JOIN channel_usage USING(seq) WHERE account=? ORDER BY seq`).all(account)
    await writeAtomicJson(file, { account: JSON.parse(account), messages }, undefined, true)
    return file
  }

  clear(account: string) {
    return this.statement(`DELETE FROM delivery WHERE account=? AND state NOT IN (${active})`).run(account).changes
  }

  close() { this.db?.close() }
}
