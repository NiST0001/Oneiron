import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import type { GroupTurn } from '../../../../src/main/bots/groups'
import { DeliveryError, type ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { Login } from '../../../../src/main/bots/channels/login'
import { accountId } from '../../../../src/main/bots/channels/registry'
import { ChannelScheduler } from '../../../../src/main/bots/channels/scheduler'

it.each(['cancel', 'clear'] as const)('keeps confirmed channel parts and attributes late memory usage across %s', async action => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-channel-delivery-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'qq', appId: 'app', botId: 'a', secret: 'test', settings: { mentionSeconds: 0 } }
  const id = accountId(account)
  const bot = { botId: 'a', name: 'A', settings: { ...botSettings('direct'), qqIndependentContext: true } } as Bot
  const message = { kind: 'group' as const, conversation: 'room', sender: 'speaker', id: 'first', text: 'hello' }
  let events!: ChannelEvents, release!: () => void
  const waiting = new Promise<void>(resolve => { release = resolve })
  const turns: GroupTurn[] = []
  const login = new Login(account, {
    async run(e) { events = e },
    async reply(_, text) {
      if (text === 'head tail') return { sent: 'head', rest: ' tail' }
      throw new DeliveryError('offline', ' ta', [{ id: 'part', text: ' ta', refIdx: 'ref' }])
    }
  }, { open: async () => bot }, async (_, turn) => {
    turns.push(turn)
    if (!turn.delivery) return { text: 'head tail', channelMemory: { independent: true, tasks: [],
      input: { id: turn.id, parentId: null, role: 'user', text: message.text } } }
    if (turn.delivery.sent !== 'head') await waiting
    return { text: '', usage: { tokens: 3 } }
  }, journal, new ChannelScheduler(), () => {})
  try {
    events.receive(message)
    events.receive({ ...message, id: 'next', text: '继续' })
    await vi.waitFor(() => expect(turns).toHaveLength(3))
    expect(turns.map(turn => turn.delivery?.sent)).toEqual([undefined, 'head', ' ta'])
    expect(turns[2]?.delivery?.memory).toMatchObject({ independent: true, continuation: true, tasks: [] })
    expect(journal.activity(id)).toMatchObject([{ state: 'failed' }, { state: 'more', tokens: 3 }])
    if (action === 'clear') {
      journal.clear(id)
      journal.receive(id, { ...message, id: 'other' }, true)
      expect(journal.receive(id, { ...message, id: 'reuse' }, true)).toBe(2)
    }
    login.controller.abort()
    release()
    await login.stop()
    if (action === 'clear') expect(journal.activity(id)[0]?.tokens).toBeNull()
    else {
      expect(journal.activity(id)[0]).toMatchObject({ state: 'failed', tokens: 3 })
      expect(journal.quote(id, 'room', 'ref', [])).toMatchObject({ id: 'part', answer: ' ta' })
      expect(journal.groupRows(id, 'room', 3, 0, 2, []).at(-1)?.answer).toBe(' ta')
    }
  } finally {
    release()
    await login.stop()
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})
