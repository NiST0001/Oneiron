import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import { channelPersonId } from '../../../../src/main/bots/channels/identity'
import { groupWindow } from '../../../../src/main/bots/channels/group-window'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { accountId } from '../../../../src/main/bots/channels/registry'
import { sharedWindow } from '../../../../src/main/bots/shared-window'

const account = { provider: 'qq', appId: '1', botId: 'a', secret: '' }
const group = { kind: 'group' as const, conversation: '9', sender: '42', nickname: 'Lee', id: '1', text: 'hello' }
const direct = { ...group, kind: 'direct' as const, conversation: '42' }

it('scopes official OpenIDs by room and bridge QQ numbers by service and account', () => {
  const other = { ...group, conversation: '10' }
  const bridge = { ...account, provider: 'milky' }
  const id = channelPersonId(bridge, direct)
  expect(id).toMatch(/^channel:/)
  expect(channelPersonId(bridge, group)).toBe(id)
  expect(channelPersonId(bridge, other)).toBe(id)
  expect(new Set([id, channelPersonId({ ...bridge, appId: '2' }, direct),
    channelPersonId({ ...bridge, provider: 'napcat' }, direct), channelPersonId(account, group),
    channelPersonId(account, other), channelPersonId(account, direct)]).size).toBe(6)
})

it('keeps speaker identities across journal and live views without changing bot or quote attribution', async () => {
  const root = await mkdtemp(join(tmpdir(), 'channel-identity-'))
  const journal = new ChannelJournal(root)
  const key = accountId(account), bot = { botId: 'a', name: 'Bot', settings: botSettings('direct') } as Bot
  try {
    journal.mark(journal.receive(key, group)!, 'sent', '', 'reply')
    const message = { ...group, sender: '43', id: '2', quoteId: '1' }
    const seq = journal.receive(key, message)!
    const { messages } = groupWindow(journal, account, bot, [{ message, seq }])
    const original = channelPersonId(account, group)
    expect(messages.map(m => m.personId)).toEqual([original, undefined, channelPersonId(account, message)])
    expect(messages.at(-1)?.quote?.text).toBe(group.text)
    journal.mark(journal.receive(key, direct)!, 'sent', '', 'private')
    const peer = channelPersonId(account, direct)
    expect(journal.history(key, direct, 8, bot.botId, bot.name, seq + 2).messages[0]?.personId).toBe(peer)
    const window = sharedWindow([], 0, 0, bot.settings, journal.recentQQ([key], bot), bot.botId)
    expect(window.recent.map(m => m.id)).toEqual([original, 'self', peer, 'self'])
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})
