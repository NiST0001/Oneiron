import type { StatementSync } from 'node:sqlite'
import type { ChannelReadRequest } from '../../../../shared/desktop-protocol/bot-channels'

export interface ReplyLink {
  partId?: string
  length: number
  quote?: { seq: number; id: string; personId: string }
}

// Keep the delivered text literal. Only model-facing history and memory need attribution.
export function attributedReply(text: string, links?: ReplyLink[]) {
  if (!links?.length) return text
  let start = 0
  return links.map(({ length, quote }) => {
    const body = text.slice(start, start + length)
    start += length + 1
    return (quote ? `【回复 #${quote.seq} ${quote.personId}】` : '【无引用】') + body
  }).join('\n')
}

export interface GroupRow {
  replyLinks?: ReplyLink[]
  seq: number
  time: number
  sender: string
  name: string
  text: string
  answer: string
  id: string
  quoteId?: string
  state: string
}

const fields = `seq,time,sender,name,body AS text,answer,state,quoteId,replyLinks,
  CASE WHEN state='outbound' THEN substr(message,5) ELSE message END AS id`
const visible = `account=? AND kind='group' AND room=? AND state<>'blocked'
  AND sender NOT IN (SELECT value FROM json_each(?))`

function row(data: Record<string, unknown>): GroupRow {
  return { seq: Number(data.seq), time: Number(data.time), sender: String(data.sender), name: String(data.name),
    text: String(data.text), answer: String(data.answer), id: String(data.id), state: String(data.state),
    ...(data.replyLinks ? { replyLinks: JSON.parse(String(data.replyLinks)) as ReplyLink[] } : {}),
    ...(data.quoteId ? { quoteId: String(data.quoteId) } : {}) }
}

export abstract class GroupJournal {
  protected abstract statement(sql: string): StatementSync

  groupIds(account: string): string[] {
    return this.statement(`SELECT room FROM delivery WHERE account=? AND kind='group' AND state<>'blocked'
      GROUP BY room ORDER BY max(seq) DESC`).all(account).map(r => String(r.room))
  }

  groupRows(account: string, room: string, before: number, since: number, limit: number, blocked: string[]) {
    return this.statement(`SELECT ${fields} FROM delivery WHERE ${visible} AND seq<? AND time>=?
      ORDER BY seq DESC LIMIT ?`).all(account, room, JSON.stringify(blocked), before, since, limit).reverse().map(row)
  }

  groupUpdates(account: string, room: string, after: number, since: number, limit: number, blocked: string[]) {
    return this.statement(`SELECT ${fields} FROM delivery WHERE ${visible} AND seq>? AND time>=? AND state<>'outbound'
      ORDER BY seq DESC LIMIT ?`).all(account, room, JSON.stringify(blocked), after, since, limit).reverse().map(row)
  }

  quote(account: string, room: string, id: string, blocked: string[], before = Number.MAX_SAFE_INTEGER, directSender?: string): GroupRow | undefined {
    const scope = directSender === undefined ? visible : "account=? AND kind='direct' AND room=? AND sender=? AND state<>'blocked'"
    const data = this.statement(`WITH parts AS (SELECT deliverySeq,partId,partText FROM reply_part WHERE partId=? OR refIdx=?)
      SELECT ${fields},replyId,partId,partText FROM delivery LEFT JOIN parts ON deliverySeq=seq
      WHERE ${scope} AND seq<? AND ((state<>'outbound' AND message=?) OR (state='outbound' AND message=?)
        OR messageIndex=? OR replyId=? OR partId IS NOT NULL) ORDER BY seq DESC LIMIT 1`)
      .get(id, id, account, room, directSender ?? JSON.stringify(blocked), before, id, 'out:' + id, id, id)
    if (!data) return
    const original = row(data)
    if (data.replyId !== id && data.partId === null) return original
    const part = String(data.partId ?? id)
    const link = original.replyLinks?.find(item => item.partId === part)
    return { ...original, id: part, quoteId: link ? link.quote?.id : original.id, sender: '', name: '', text: '', state: 'outbound',
      answer: String(data.partText ?? original.answer) }
  }

  readGroup(account: string, request: ChannelReadRequest, blocked: string[]) {
    const { room, operation, seq, limit = 20 } = request
    if (!room) throw new Error('请指定群')
    if (!Number.isSafeInteger(limit) || limit < 1) throw new Error('条数须为正整数')
    const args = [account, room, JSON.stringify(blocked)]
    const select = `SELECT ${fields} FROM delivery WHERE ${visible}`
    let messages: GroupRow[]
    switch (operation) {
      case 'members': {
        // SQLite takes the bare nickname from the row with the greatest sequence.
        const members = this.statement(`SELECT sender,name,max(seq) AS seq FROM delivery WHERE ${visible}
          AND sender<>'' GROUP BY sender ORDER BY max(seq) DESC LIMIT ?`).all(...args, limit)
        return { room, members }
      }
      case 'unread': {
        messages = this.statement(`${select} AND state<>'outbound' AND seq>coalesce(
          (SELECT seq FROM group_read WHERE account=? AND room=?),0) ORDER BY seq LIMIT ?`)
          .all(...args, account, room, limit).map(row)
        break
      }
      case 'context': {
        if (seq === undefined) throw new Error('请指定消息序号')
        const anchor = this.statement(`${select} AND seq=?`).get(...args, seq)
        if (!anchor) return { room, messages: [] }
        const earlier = this.groupRows(account, room, seq, 0, limit - 1, blocked)
        const later = this.statement(`${select} AND seq>? ORDER BY seq LIMIT ?`)
          .all(...args, seq, limit - 1 - Math.min(earlier.length, Math.floor(limit / 2))).map(row)
        messages = [...earlier, row(anchor), ...later].slice(-limit)
        break
      }
      case 'search': {
        const query = request.query?.trim()
        if (!query) throw new Error('请输入搜索词')
        messages = this.statement(`${select} AND seq<? AND (instr(lower(body),lower(?)) OR instr(lower(answer),lower(?))
          OR instr(lower(name),lower(?)) OR sender=?) ORDER BY seq DESC LIMIT ?`)
          .all(...args, seq ?? Number.MAX_SAFE_INTEGER, query, query, query, query, limit).reverse().map(row)
        break
      }
      case 'recent':
        messages = this.groupRows(account, room, seq ?? Number.MAX_SAFE_INTEGER, 0, limit, blocked)
        break
      default: throw new Error('请选择群消息读取方式')
    }
    const results = messages.map(message => {
      const original = message.quoteId && this.quote(account, room, message.quoteId, blocked, message.seq)
      if (!original) return message
      const { seq, sender, name, text, answer, state } = original
      return { ...message, quote: { seq, sender, name, text: state === 'outbound' ? answer : text } }
    })
    const last = results.at(-1)
    if (operation === 'unread' && last) this.statement(`INSERT INTO group_read(account,room,seq) VALUES(?,?,?)
      ON CONFLICT(account,room) DO UPDATE SET seq=excluded.seq`).run(account, room, last.seq)
    return { room, messages: results }
  }
}
