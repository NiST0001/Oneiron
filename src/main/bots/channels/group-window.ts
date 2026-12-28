import type { Bot } from '../../../shared/bots'
import type { Message } from '../groups'
import { recentMessages } from '../groups/context'
import type { Account, IncomingText } from './adapter'
import type { ChannelJournal } from './journal'
import { channelPersonId } from './identity'
import { groupSettings } from './settings'
import { attributedReply } from './journal/groups'
import { accountId, permitted } from './registry'

export interface Entry { message: IncomingText; seq: number }

export function groupWindow(journal: ChannelJournal, account: Account, bot: Bot, batch: Entry[], target = batch.at(-1)!) {
  const { message: m, seq } = target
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
  const since = (m.timestamp ?? Date.now()) - settings.minutes * 60000
  const budget = { ...bot.settings, contextTurns: Math.min(settings.limit, bot.settings.contextTurns),
    contextTokens: Math.min(settings.tokens, bot.settings.contextTokens) }
  // Reserve the reply target. The room reader claims visible follow-ups from the pending batch.
  const later = journal.groupUpdates(id, room, seq, since, settings.limit - 1, blocked).map(row => ({
    seq: row.seq * 2, time: row.time, botId: null, name: name(row.sender, row.name),
    personId: channelPersonId(account, { kind: 'group', conversation: room, sender: row.sender }),
    text: row.text, notice: 0, quote: quote(row.quoteId, row.seq)
  }))
  const current = { seq: seq * 2, time: m.timestamp ?? Date.now(), botId: null, name: name(m.sender, m.nickname),
    personId: channelPersonId(account, m), text: m.text, notice: 0, quote: quote(m.quoteId) }
  // Reserve the trigger before spending the remaining budget on the newest context.
  const updates = recentMessages([...later, current], budget).slice(0, -1)
  const rows = journal.groupRows(id, room, seq, since, settings.limit - 1 - updates.length, blocked)
  const history: Message[] = []
  for (const row of rows) {
    const self = row.state === 'outbound'
    if (!self) history.push({ seq: row.seq * 2, time: row.time, botId: null, name: name(row.sender, row.name),
      personId: channelPersonId(account, { kind: 'group', conversation: room, sender: row.sender }),
      text: row.text, notice: 0, quote: quote(row.quoteId, row.seq) })
    if (row.answer) history.push({ seq: row.seq * 2 + 1, time: row.time, botId: bot.botId, name: bot.name,
      text: attributedReply(row.answer, row.replyLinks), notice: 0, memberPost: self })
  }
  const visible = recentMessages([...history, ...updates, current], budget)
  const messages = [...visible.slice(0, -1 - updates.length), current]
  const reactions = account.provider === 'onebot11'
    ? journal.recentReactions(id, room, since, settings.limit, blocked) : undefined
  return { messages, updates, reactions: reactions?.length ? reactions : undefined, channelRoom: { provider: account.provider, appId: account.appId, room },
    ...groupMedia(account, batch, messages, updates, settings) }
}

export function groupMedia(account: Account, batch: Entry[], messages: Message[], updates: Message[],
  settings = groupSettings(account, batch[0]!.message.conversation)) {
  const included = new Set([...messages, ...updates].map(row => row.seq))
  const files = batch.flatMap(({ seq, message }) => included.has(seq * 2) && permitted(account, message)
    ? (message.media ?? []).filter(item => item.mime.startsWith('audio/') ? settings.audio : item.mime.startsWith('image/') ? settings.images : true)
      .map(item => ({ item, seq: seq * 2 })) : [])
  return { media: files.map(file => file.item), mediaSeq: files.map(file => file.seq) }
}
