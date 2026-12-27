import type { Bot } from '../../../shared/bots'
import type { Message } from '../groups'
import { recentMessages } from '../groups/context'
import type { Account, IncomingText } from './adapter'
import type { ChannelJournal } from './journal'
import { channelPersonId } from './identity'
import { groupSettings } from './settings'
import { accountId, permitted } from './registry'

export interface Entry { message: IncomingText; seq: number }

export function groupWindow(journal: ChannelJournal, account: Account, bot: Bot, batch: Entry[]) {
  const { message: m, seq } = batch.at(-1)!
  const id = accountId(account), room = m.conversation, settings = groupSettings(account, room)
  const blocked = account.blocked?.filter(p => p.kind === 'user').map(p => p.id) ?? []
  const name = (sender: string, nick?: string) => {
    const label = account.aliases?.['user:' + sender] || nick
    return label ? label + ' (' + sender + ')' : sender
  }
  const quote = (key?: string, before = seq) => {
    const row = key && journal.quote(id, room, key, blocked, before)
    if (!row) return
    const self = row.state === 'outbound'
    return { seq: row.seq * 2 + Number(self), name: self ? bot.name : name(row.sender, row.name), text: self ? row.answer : row.text }
  }
  const rows = journal.groupRows(id, room, seq, (m.timestamp ?? Date.now()) - settings.minutes * 60000, settings.limit - 1, blocked)
  const history: Message[] = []
  for (const row of rows) {
    const self = row.state === 'outbound'
    if (!self) history.push({ seq: row.seq * 2, time: row.time, botId: null, name: name(row.sender, row.name),
      personId: channelPersonId(account, { kind: 'group', conversation: room, sender: row.sender }),
      text: row.text, notice: 0, quote: quote(row.quoteId, row.seq) })
    if (row.answer) history.push({ seq: row.seq * 2 + 1, time: row.time, botId: bot.botId, name: bot.name,
      text: row.answer, notice: 0, memberPost: self })
  }
  history.push({ seq: seq * 2, time: m.timestamp ?? Date.now(), botId: null, name: name(m.sender, m.nickname),
    personId: channelPersonId(account, m), text: m.text, notice: 0, quote: quote(m.quoteId) })
  const messages = recentMessages(history, { ...bot.settings, contextTurns: Math.min(settings.limit, bot.settings.contextTurns),
    contextTokens: Math.min(settings.tokens, bot.settings.contextTokens) })
  const included = new Set(messages.map(row => row.seq))
  const media = batch.flatMap(entry => included.has(entry.seq * 2) && permitted(account, entry.message) ? entry.message.media ?? [] : [])
    .filter(item => item.mime.startsWith('audio/') ? settings.audio : item.mime.startsWith('image/') ? settings.images : true)
  return { messages, media, channelRoom: { provider: account.provider, appId: account.appId, room } }
}
