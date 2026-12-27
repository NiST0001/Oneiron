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
import { replyLines, replyPreview, sendReplies } from '../../../../src/main/bots/channels/replies'
import { ChannelScheduler } from '../../../../src/main/bots/channels/scheduler'

it('streams the first bubble even when the separator crosses delta boundaries', () => {
  const preview = replyPreview()
  expect(['第一', '条\n[', '[NE', 'XT:0.', '5]]\n第二条'].map(preview).join('')).toBe('第一条\n')
  expect(['[', '普通链接](url)'].map(replyPreview()).join('')).toBe('[普通链接](url)')
})

it('waits for the line ending before treating a complete-looking delta as a separator', () => {
  const preview = replyPreview()
  expect(preview('开头\n[[NEXT:0.5]]')).toBe('开头\n')
  expect(preview(' 是示例\n后文')).toBe('[[NEXT:0.5]] 是示例\n后文')
  expect(preview('\n[[NEXT:0]]')).toBe('\n')
  expect(preview('\n下一条')).toBe('')
})

it.each(['````ts\n```\n[[NEXT:1]]\n  ````', '~~~\n[[NEXT:2]]\n~~~', '    [[NEXT:0]]', '\t[[NEXT:1]]'])(
  'preserves literal markers in code during streaming and final delivery: %s', code => {
    const text = code + '\r\n[[NEXT:0.25]]\r\n后文'
    expect([...text].map(replyPreview()).join('')).toBe(code + '\r\n')
    expect(replyLines(text)).toEqual([{ text: code, pause: 0 }, { text: '后文', pause: 250 }])
    expect(replyLines(code, true)).toEqual([{ text: code, pause: 0 }])
  })

it('sends a sequence in order, keeping ordinary line breaks and stopping during a pause', async () => {
  const lines = replyLines('a\nb\n[[NEXT:0.5]]\nc\n[[NEXT:2]]\nd')
  const message = { kind: 'direct' as const, conversation: '1', sender: '1', id: 'm', text: 'hello' }
  const controller = new AbortController()
  const sent: string[] = []
  expect(lines.map(line => line.pause)).toEqual([0, 500, 2000])
  const pending = sendReplies({ async run() {}, async reply(_, text) {
    sent.push(text)
    return { messageId: String(sent.length) }
  } }, message, lines, controller.signal, () => !controller.signal.aborted)
  await Promise.resolve()
  expect(sent).toEqual(['a\nb'])
  controller.abort()
  await expect(pending).rejects.toMatchObject({ sent: 'a\nb', parts: [{ id: '1', text: 'a\nb' }] })
  expect(sent).toHaveLength(1)
})

it('settles only confirmed messages from a single group action and quotes each reply separately', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-many-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'milky', appId: '1', botId: 'a', secret: 'test', settings: { mentionSeconds: 0 } }
  const bot = { botId: 'a', name: 'A', settings: botSettings('direct') } as Bot
  const turns: GroupTurn[] = [], sent: string[] = []
  let events!: ChannelEvents
  const login = new Login(account, {
    async run(e) { events = e },
    async reply(_, text) {
      sent.push(text)
      if (text === 'third') throw new Error('offline')
      return { messageId: String(sent.length) }
    }
  }, { open: async () => bot }, async (_, turn) => {
    turns.push(turn)
    return turn.delivery ? { text: '' } : {
      text: 'first\n[[NEXT:0]]\nsecond\n[[NEXT:0]]\nthird\n[[NEXT:0]]\nfourth',
      channelMemory: { independent: false, tasks: [], input: { id: turn.id, parentId: null, role: 'user', text: 'hello' } }
    }
  }, journal, new ChannelScheduler(), () => {})
  try {
    events.receive({ kind: 'group', conversation: '9', sender: '42', id: 'm', text: 'hello' })
    await vi.waitFor(() => expect(turns).toHaveLength(2))
    expect(sent).toEqual(['first', 'second', 'third'])
    expect(turns[1]?.delivery?.sent).toBe('first\nsecond')
    expect(journal.quote(accountId(account), '9', '2', [])?.answer).toBe('second')
  } finally {
    await login.stop()
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})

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
