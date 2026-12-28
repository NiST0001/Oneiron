import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { DatabaseSync, type StatementSync } from 'node:sqlite'
import { writeAtomicJson } from '../../atomic-json-file'
import { channelName } from '../../../shared/desktop-protocol/bot-channels'
import type { Bot, GroupHistory } from '../../../shared/bots'
import type { GroupRunner, Message } from '../groups'
import type { IncomingText, Peer, ReplyLine, ReplyPart } from './adapter'
import type { QQGroup } from './qq-groups'
import { ImageJournal, pictureSchema } from './journal/images'
import { attributedReply, type ReplyLink } from './journal/groups'
import { channelPersonId, channelTopic } from './identity'

export type Delivery = 'queued' | 'busy' | 'running' | 'sending' | 'sent' | 'more' | 'ignored' | 'observed' | 'merged' | 'failed' | 'blocked' | 'expired' | 'pending' | 'interrupted'
type Usage = Awaited<ReturnType<GroupRunner>>['usage']
function dialogue(row: Record<string, unknown>, botId: string, name: string, personId: string): Message[] {
  const seq = Number(row.seq) * 2, time = Number(row.time)
  if (row.state === 'outbound') return [{ seq, time, botId, name, text: String(row.answer), notice: 0, memberPost: true }]
  const messages: Message[] = [{ seq, time, botId: null, personId, name: String(row.name || row.sender), text: String(row.body), notice: 0 }]
  if (row.answer) messages.push({ seq: seq + 1, time, botId, name,
    text: attributedReply(String(row.answer), row.replyLinks ? JSON.parse(String(row.replyLinks)) : undefined), notice: 0 })
  return messages
}

const active = "'queued','busy','running','sending'"

// Commit the incoming identity before dispatch. Only queued rows are known to
// have never crossed the runtime boundary; other interrupted work is read-only.
export class ChannelJournal extends ImageJournal {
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
      ${pictureSchema};
      CREATE TABLE IF NOT EXISTS channel_notice (
        seq INTEGER PRIMARY KEY, account TEXT, time INTEGER, kind TEXT, room TEXT, sender TEXT, detail TEXT, payload TEXT,
        UNIQUE(account,time,room,sender,payload));
      CREATE INDEX IF NOT EXISTS channel_notice_account ON channel_notice(account,seq);
      CREATE TABLE IF NOT EXISTS qq_group (account TEXT, room TEXT, state TEXT, PRIMARY KEY(account, room));
      CREATE TABLE IF NOT EXISTS reply_part (
        deliverySeq INTEGER REFERENCES delivery(seq) ON DELETE CASCADE, partId TEXT, partText TEXT, refIdx TEXT,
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
    for (const key of ['quoteId', 'replyId', 'messageIndex', 'replyLinks', 'turnId']) {
      if (!columns.some(c => c.name === key)) db.exec(`ALTER TABLE delivery ADD COLUMN ${key} TEXT`)
    }
    for (const key of ['awaitMention', 'mergedInto']) {
      if (!columns.some(c => c.name === key)) db.exec(`ALTER TABLE delivery ADD COLUMN ${key} INTEGER`)
    }
    if (!db.prepare('PRAGMA table_info(reply_part)').all().some(c => c.name === 'refIdx')) {
      db.exec('ALTER TABLE reply_part ADD COLUMN refIdx TEXT')
    }
    db.exec(`CREATE INDEX IF NOT EXISTS channel_turn ON delivery(turnId) WHERE turnId IS NOT NULL;
      CREATE INDEX IF NOT EXISTS reply_part_ref ON reply_part(refIdx,deliverySeq) WHERE refIdx IS NOT NULL;
      CREATE INDEX IF NOT EXISTS merged_batch ON delivery(mergedInto,seq) WHERE mergedInto IS NOT NULL;
      CREATE INDEX IF NOT EXISTS group_message ON delivery(account,room,message) WHERE kind='group';
      CREATE INDEX IF NOT EXISTS group_message_index ON delivery(account,room,messageIndex) WHERE messageIndex IS NOT NULL;
      CREATE INDEX IF NOT EXISTS group_reply ON delivery(account,room,replyId) WHERE kind='group' AND replyId IS NOT NULL`)
    this.db = db
    return db
  }

  protected statement(sql: string) {
    let query = this.statements.get(sql)
    if (!query) { query = this.open().prepare(sql); this.statements.set(sql, query) }
    return query
  }

  receive(account: string, m: IncomingText, observed = false, official = false) {
    // A full-stream observation can precede the explicit @ for the same message.
    const row = this.statement(`INSERT INTO delivery(account,kind,room,sender,message,time,name,body,state,quoteId,messageIndex,awaitMention)
      VALUES(?,?,?,?,?,?,?,?,?,?,?,?)
      ON CONFLICT(account,kind,room,sender,message) DO UPDATE SET state='queued',awaitMention=NULL,
        body=excluded.body,quoteId=coalesce(excluded.quoteId,delivery.quoteId),messageIndex=coalesce(excluded.messageIndex,delivery.messageIndex)
      WHERE delivery.state='observed' AND delivery.awaitMention=1 AND ?
      RETURNING seq,quoteId`).get(account, m.kind, m.conversation, m.sender, m.id,
        m.timestamp ?? Date.now(), m.nickname ?? '', m.text, observed ? 'observed' : 'queued', m.quoteId ?? null, m.messageIndex ?? null,
        official && observed && m.optionalReply ? 1 : null, Number(official && !observed && !m.optionalReply))
    if (!row) return
    if (row.quoteId) m.quoteId = String(row.quoteId)
    const seq = Number(row.seq)
    if (!observed && (m.media?.length || m.forwards?.length || m.optionalReply || m.channelId)) {
      this.statement('INSERT INTO pending_media VALUES(?,?)').run(seq, JSON.stringify({ media: m.media, forwards: m.forwards, optionalReply: m.optionalReply, channelId: m.channelId }))
    }
    return seq
  }

  outgoing(account: string, peer: Peer, messageId: string, text: string, refIdx?: string) {
    const group = peer.kind === 'group'
    const row = this.statement(`INSERT INTO delivery(account,kind,room,sender,message,time,name,body,state,answer,messageIndex)
      VALUES(?,?,?,?,?,?,'','','outbound',?,?)`).run(account, group ? 'group' : 'direct', peer.id,
        group ? '' : peer.id, 'out:' + messageId, Date.now(), text, refIdx ?? null)
    return Number(row.lastInsertRowid)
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
      if (data.forwards) message.forwards = data.forwards
      message.optionalReply = data.optionalReply
      message.channelId = data.channelId
    }
    return message
  }

  mark(seq: number, delivery: Delivery | { mergedInto: number }, detail = '', answer = '', rest: string | ReplyLine[] = '', replyId?: string | ReplyPart[],
    links?: ReplyLink[], turnId?: string) {
    const state = typeof delivery === 'string' ? delivery : 'merged'
    const mergedInto = typeof delivery === 'string' ? null : delivery.mergedInto
    if (state !== 'pending' && state !== 'queued') this.statement('DELETE FROM pending_media WHERE seq=?').run(seq)
    // SQLite TEXT keeps legacy remainders; BLOB stores already parsed QQ lines, even mid-fence.
    const remainder = typeof rest === 'string' ? rest : Buffer.from(JSON.stringify(rest))
    this.statement('UPDATE delivery SET state=?, detail=?, answer=?, rest=?, replyId=?, mergedInto=?, replyLinks=?, turnId=? WHERE seq=?')
      .run(state, detail, answer, remainder, typeof replyId === 'string' ? replyId : replyId?.[0]?.id ?? null, mergedInto,
        links?.length ? JSON.stringify(links) : null, turnId ?? null, seq)
    if (Array.isArray(replyId)) {
      this.statement(`INSERT INTO reply_part(deliverySeq,partId,partText,refIdx)
        SELECT ?,value->>'id',value->>'text',value->>'refIdx' FROM json_each(?)`)
        .run(seq, JSON.stringify(replyId))
    }
  }

  record(seq: number, account: string, m: IncomingText, usage: Usage) {
    // History can be cleared and its rowid reused while delivery memory is running.
    if (usage) this.statement(`INSERT INTO channel_usage SELECT seq,?,?,? FROM delivery
      WHERE seq=? AND account=? AND kind=? AND room=? AND sender=? AND message=?
      ON CONFLICT(seq) DO UPDATE SET tokens=tokens+excluded.tokens,
        partial=partial OR excluded.partial OR ((cost IS NULL) <> (excluded.cost IS NULL)),
        cost=CASE WHEN cost IS NULL THEN excluded.cost ELSE cost+coalesce(excluded.cost,0) END`)
      .run(usage.tokens, usage.cost ?? null, Number(!!usage.partial), seq, account, m.kind, m.conversation, m.sender, m.id)
  }

  history(account: string, m: IncomingText, turns: number, botId: string, name: string, before: number) {
    const rows = this.statement(`SELECT seq,time,sender,name,body,answer,rest,state,replyLinks FROM delivery
      WHERE account=? AND kind=? AND room=? AND sender=? AND seq<? AND (answer<>'' OR state='ignored') ORDER BY seq DESC LIMIT ?`)
      .all(account, m.kind, m.conversation, m.sender, before, turns)
    // Silent turns count towards context, but only a delivered answer supersedes its predecessor's remainder.
    const latest = rows[0]?.state === 'ignored' ? this.statement(`SELECT rest FROM delivery
      WHERE account=? AND kind=? AND room=? AND sender=? AND seq<? AND answer<>'' ORDER BY seq DESC LIMIT 1`)
      .get(account, m.kind, m.conversation, m.sender, before) : rows[0]
    const rest = latest?.rest instanceof Uint8Array
      ? JSON.parse(Buffer.from(latest.rest).toString()) as ReplyLine[]
      : String(latest?.rest ?? '')
    const [, provider, appId] = JSON.parse(account)
    const personId = channelPersonId({ provider, appId }, m)
    const messages = rows.reverse().flatMap(row => dialogue(row, botId, name, personId))
    if (m.kind !== 'direct' || !m.quoteId) return { messages, rest }
    const row = this.quote(account, m.conversation, m.quoteId, [], before, m.sender)
    if (!row) return { messages, rest }
    const self = row.state === 'outbound'
    // Replies occupy the second slot of a dialogue; proactive posts have only one.
    const quote = { seq: row.seq * 2 + Number(self && row.sender === ''), name: self ? name : row.name || row.sender,
      text: self ? row.answer : row.text }
    return { messages, rest, quote }
  }

  recentQQ(accounts: string[], bot: Pick<Bot, 'botId' | 'name' | 'settings'>): GroupHistory[] {
    // Limit turns before expanding their members. Pre-link history keeps each
    // merged line separate rather than guessing its trigger from adjacency.
    const rows = this.statement(`WITH recent AS (
      SELECT seq,time FROM delivery WHERE account IN (SELECT value FROM json_each(?))
        AND (answer<>'' OR state='ignored' OR (state='merged' AND mergedInto IS NULL))
      ORDER BY time DESC,seq DESC LIMIT ?)
      SELECT r.seq AS anchor,d.account,d.seq,d.time,d.kind,d.room,d.sender,d.name,d.body,d.answer,d.state,d.replyLinks
      FROM recent r JOIN delivery d ON d.seq=r.seq OR d.mergedInto=r.seq
      ORDER BY r.time,r.seq,d.seq`).all(JSON.stringify(accounts), bot.settings.contextTurns)
    const history: GroupHistory[] = []
    for (let i = 0; i < rows.length;) {
      const row = rows[i]!, anchor = Number(row.anchor)
      const [, provider, appId] = JSON.parse(String(row.account))
      const message = { kind: row.kind === 'group' ? 'group' as const : 'direct' as const,
        conversation: String(row.room), sender: String(row.sender) }
      const name = provider !== 'qq' ? channelName(provider) + ' ' + appId + (row.kind === 'group' ? ' 群 ' : ' 私聊 ') + row.room
        : row.kind === 'group' ? 'QQ 群聊' : 'QQ 私聊'
      const topic: GroupHistory = { id: channelTopic({ provider, appId }, message), name, source: name, messages: [] }
      let reply: Message | undefined
      do {
        const entry = rows[i++]!
        const personId = channelPersonId({ provider, appId }, { ...message, sender: String(entry.sender) })
        const [line, answer] = dialogue(entry, bot.botId, bot.name, personId)
        topic.messages.push(line!)
        if (answer) reply = answer
      } while (rows[i]?.anchor === anchor)
      // Follow-ups may have arrived after the trigger but before the answer.
      if (topic.messages.length > 1) topic.anchorSeq = anchor * 2
      if (reply) topic.messages.push(reply)
      history.push(topic)
    }
    return history
  }

  deliveryStatus(botId: string, turn: string) {
    return this.statement(`SELECT state,detail,answer<>'' AS hasAnswer,replyId IS NOT NULL AS receipt
      FROM delivery WHERE turnId=? AND json_extract(account,'$[0]')=?`).get(turn, botId)
  }

  recordNotice(account: string, m: IncomingText) {
    return this.statement('INSERT OR IGNORE INTO channel_notice(account,time,kind,room,sender,detail,payload) VALUES(?,?,?,?,?,?,?)')
      .run(account, m.timestamp!, m.kind, m.conversation, m.sender, m.text, JSON.stringify(m.notice)).changes
  }

  recentReactions(account: string, room: string, since: number, limit: number, blocked: string[]) {
    const rows = this.statement(`SELECT time,sender,payload FROM channel_notice WHERE account=? AND kind='group'
      AND room=? AND time>=? AND sender NOT IN (SELECT value FROM json_each(?))
      AND json_extract(payload,'$.type')='group_msg_emoji_like' ORDER BY seq DESC LIMIT ?`)
      .all(account, room, since, JSON.stringify(blocked), limit)
    return rows.reverse().map(({ time, sender, payload }) => {
      const { messageId, messageSeq, subType, likes } = JSON.parse(String(payload))
      return { time: Number(time), userId: String(sender), messageId: messageId ? String(messageId) : undefined,
        messageSeq, action: subType, likes }
    })
  }

  notifications(account: string, count = 30, before = Number.MAX_SAFE_INTEGER) {
    return this.statement('SELECT seq,time,kind,room,sender,detail,payload FROM channel_notice WHERE account=? AND seq<? ORDER BY seq DESC LIMIT ?')
      .all(account, before, count).map(({ payload, ...row }) => ({ ...row, ...JSON.parse(String(payload)) }))
  }

  activity(account: string) {
    return this.statement(`SELECT seq,time,kind,room,sender,name,state,detail,tokens,cost,partial,
      answer<>'' AS hasAnswer,replyId IS NOT NULL AS receipt FROM delivery
      LEFT JOIN channel_usage USING(seq) WHERE account=? ORDER BY seq DESC LIMIT 20`).all(account)
      .concat(this.statement(`SELECT seq,time,kind,room,sender,detail,'notice' AS state FROM channel_notice
        WHERE account=? ORDER BY seq DESC LIMIT 20`).all(account))
      .sort((a, b) => Number(b.time) - Number(a.time)).slice(0, 20)
  }

  pending(account: string) {
    return this.statement(`SELECT seq,time,kind,room,sender FROM delivery WHERE account=? AND state='pending' ORDER BY seq`).all(account)
  }

  async export(account: string, directory: string) {
    const file = join(directory, `oneiron-channel-${randomUUID()}.json`)
    const messages = this.statement(`SELECT * FROM delivery LEFT JOIN channel_usage USING(seq) WHERE account=? ORDER BY seq`).all(account)
    const notices = this.notifications(account, -1)
    await writeAtomicJson(file, { account: JSON.parse(account), messages, ...(notices.length && { notices }) }, undefined, true)
    return file
  }

  qqGroups(account: string) {
    return new Map(this.statement('SELECT room,state FROM qq_group WHERE account=?').all(account)
      .map(row => [String(row.room), JSON.parse(String(row.state)) as QQGroup] as const))
  }

  saveQQGroup(account: string, room: string, state: QQGroup) {
    this.statement('INSERT OR REPLACE INTO qq_group VALUES(?,?,?)').run(account, room, JSON.stringify(state))
  }

  clear(account: string, forgetGroups = false) {
    this.statement('DELETE FROM channel_notice WHERE account=?').run(account)
    if (forgetGroups) this.statement('DELETE FROM qq_group WHERE account=?').run(account)
    return this.statement(`DELETE FROM delivery WHERE account=? AND state NOT IN (${active})`).run(account).changes
  }

  close() { this.db?.close() }
}
