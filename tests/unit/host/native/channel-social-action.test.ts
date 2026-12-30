import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { Login } from '../../../../src/main/bots/channels/login'
import { accountId } from '../../../../src/main/bots/channels/registry'
import { ChannelScheduler } from '../../../../src/main/bots/channels/scheduler'

it('keeps targeted posts separate from tool and partial reply receipts on the triggering turn', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-social-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'onebot11', appId: '1', botId: 'a', secret: 'test', settings: { mentionSeconds: 0 } }
  const bot = { botId: 'a', name: 'A', settings: botSettings('direct') } as Bot
  const peer = { kind: 'group' as const, id: '8' }
  const id = accountId(account)
  const delivered: string[] = []
  let events!: ChannelEvents
  const login = new Login(account, {
    async run(e) { events = e; e.state('online') },
    async send(target) { return 'picture-' + target.id },
    async chat(message) { return { result: {}, sent: { id: 'chat-' + message.conversation, text: 'chat' } } },
    async reply(_, text) {
      if (text === 'tail') throw new Error('offline')
      return { messageId: 'head' }
    }
  }, { open: async () => bot }, async (_, turn) => {
    if (turn.delivery) { delivered.push(turn.delivery.sent); return { text: '' } }
    const tools = login.current.get(turn.id)!
    await tools.chat({ operation: 'send', text: 'chat' })
    await tools.replyImage({ operation: 'stickerSend', emojiId: '42' })
    return { text: 'head[[NEXT]]tail', channelMemory: { independent: true, tasks: [],
      input: { id: turn.id, parentId: null, role: 'user', text: 'hello' } } }
  }, journal, new ChannelScheduler(), () => {})
  try {
    await login.outreach({ operation: 'send', ...peer, appId: '1', text: 'outbound' })
    await login.targetAction({ chat: { operation: 'send', text: 'chat' } }, peer)
    events.receive({ kind: 'group', conversation: '9', sender: '42', id: 'm', text: 'hello' })
    await vi.waitFor(() => expect(delivered).toEqual(['chat\n[图片]\nhead']))
    expect(journal.activity(id)).toMatchObject([{ state: 'failed', room: '9', sender: '42' },
      { state: 'outbound', room: '8' }, { state: 'outbound', room: '8' }])
    expect(journal.quote(id, '9', 'picture-9', [])?.answer).toBe('[图片]')
    expect(journal.quote(id, '9', 'chat-9', [])?.answer).toBe('chat')
  } finally { await login.stop(); journal.close(); await rm(root, { recursive: true, force: true }) }
})
