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
import { channelReplyLines, groupReplyLines, replyLines, replyPreview, sendReplies, singlePost } from '../../../../src/main/bots/channels/replies'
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

it('normalizes channel separators while preserving code and one receipt per tool post', () => {
  const code = '`[[NEXT:1]]`\n~~~\n[[NEXT:1]]\n~~~'
  const text = code + '\n甲[[next： .5 秒]]乙\n[[ NEXT: 0s ]]丙[[NEXT]]丁'
  expect(channelReplyLines(text)).toEqual([{ text: code + '\n甲', pause: 0 }, { text: '乙', pause: 500 },
    { text: '丙', pause: 0 }, { text: '丁', pause: 0 }])
  expect(channelReplyLines('甲\n[[NEXT:1.]]\n乙')).toEqual([{ text: '甲', pause: 0 }, { text: '乙', pause: 0 }])
  expect(singlePost({ text, file: 'a' })).toEqual({ text: code + '\n甲\n乙\n丙\n丁', file: 'a' })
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

it('keeps group quote directives out of code, private messages and visible control lines', () => {
  expect(groupReplyLines('[[QUOTE:12]]正文\n[[NEXT]]\n[[QUOTE:none]] 大家好')).toEqual([
    { text: '正文', pause: 0, quoteSeq: 12 }, { text: '大家好', pause: 0, quoteSeq: null }
  ])
  const code = '~~~\n[[QUOTE:2]]\n~~~'
  expect(groupReplyLines(code + '\n[[NEXT:0.5]]\n[[QUOTE:none]]\n全群', 6)).toEqual([
    { text: code, pause: 0, quoteSeq: 6 }, { text: '全群', pause: 500, quoteSeq: null }
  ])
  expect(replyLines('[[QUOTE:2]]\n私聊')[0]?.text).toBe('[[QUOTE:2]]\n私聊')
  expect(groupReplyLines('    [[QUOTE:2]]\n正文')[0]?.text).toBe('    [[QUOTE:2]]\n正文')
})

it('quotes the chosen speaker twice, switches, then clears the quote without changing the delivery owner', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-quote-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'milky', appId: '1', botId: 'a', secret: 'test',
    settings: { mode: 'auto' as const, mergeSeconds: 5, mentionSeconds: 0 } }
  const bot = { botId: 'a', name: 'A', settings: botSettings('direct') } as Bot
  const sent: [string, string, string | undefined][] = []
  const turns: GroupTurn[] = []
  let events!: ChannelEvents
  const login = new Login(account, {
    async run(e) { events = e },
    async reply(trigger, text, _, __, quoteId) {
      sent.push([trigger.id, text, quoteId])
      return { messageId: 'out-' + sent.length }
    }
  }, { open: async () => bot }, async (_, turn) => {
    turns.push(turn)
    if (turn.delivery) return { text: '' }
    const [first, second] = turn.messages
    return { replySeq: first!.seq, text: ['好啦', '欢迎回来', `[[QUOTE:${second!.seq}]]收到`,
      '[[QUOTE:none]]\n大家好', '不引用', '[[QUOTE:9999]]\n编号失效'].join('\n[[NEXT]]\n'),
      channelMemory: { independent: false, tasks: [], input: { id: turn.id, parentId: null, role: 'user', text: 'hello' } } }
  }, journal, new ChannelScheduler(), () => {})
  try {
    events.receive({ kind: 'group', conversation: '9', sender: '42', nickname: '同名', id: '101', text: '热情一点', optionalReply: true })
    events.receive({ kind: 'group', conversation: '9', sender: '43', nickname: '同名', id: '102', text: '插话' })
    await vi.waitFor(() => expect(turns).toHaveLength(2))
    expect(sent).toEqual([['102', '好啦', '101'], ['102', '欢迎回来', '101'], ['102', '收到', '102'],
      ['102', '大家好', ''], ['102', '不引用', ''], ['102', '编号失效', '']])
    expect(turns[1]?.delivery?.sent).toBe('好啦\n欢迎回来\n收到\n大家好\n不引用\n编号失效')
    const id = accountId(account)
    expect(journal.quote(id, '9', 'out-2', [])).toMatchObject({ answer: '欢迎回来', quoteId: '101' })
    expect(journal.quote(id, '9', 'out-3', [])?.quoteId).toBe('102')
    expect(journal.quote(id, '9', 'out-4', [])?.quoteId).toBeUndefined()
    const attributed = turns[1]?.delivery?.attributed
    expect(attributed).toContain('【回复 #2 channel:milky:1:42】欢迎回来')
    expect(attributed).toContain('【回复 #4 channel:milky:1:43】收到')
    expect(attributed).toContain('【无引用】大家好')
    expect(journal.deliveryStatus('a', turns[0]!.id)).toMatchObject({ state: 'sent', receipt: 1 })
    expect(journal.deliveryStatus('b', turns[0]!.id)).toBeUndefined()
    expect(journal.recentChannels([id], bot)[0]?.messages.at(-1)?.text).toBe(attributed)
  } finally {
    await login.stop()
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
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
      text: 'first[[NEXT:0]]second\n[[next：0秒]]\nthird\n[[NEXT:0]]\nfourth',
      channelMemory: { independent: false, tasks: [], input: { id: turn.id, parentId: null, role: 'user', text: 'hello' } }
    }
  }, journal, new ChannelScheduler(), () => {})
  try {
    events.receive({ kind: 'group', conversation: '9', sender: '42', id: 'm', text: 'hello' })
    await vi.waitFor(() => expect(turns).toHaveLength(2))
    expect(journal.deliveryStatus('a', turns[0]!.id)).toMatchObject({ state: 'failed', hasAnswer: 1 })
    expect(sent).toEqual(['first', 'second', 'third'])
    expect(journal.activity(accountId(account))[0]).toMatchObject({ detail: 'send (3/4)' })
    expect(turns[1]?.delivery?.sent).toBe('first\nsecond')
    expect(turns[1]?.delivery?.attributed).toBe('【回复 #2 channel:milky:1:42】first\n【回复 #2 channel:milky:1:42】second')
    expect(journal.quote(accountId(account), '9', '2', [])?.answer).toBe('second')
  } finally {
    await login.stop()
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})

it('delivers a question, a QQ continuation and a later mention in order within one collection window', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-group-continue-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'qq', appId: 'app', botId: 'a', secret: 'test', settings: { mentionSeconds: 5 } }
  const bot = { botId: 'a', name: 'A', settings: botSettings('direct') } as Bot
  const message = { kind: 'group' as const, conversation: 'room', sender: 'speaker', id: 'first', text: 'hello' }
  const id = accountId(account)
  journal.mark(journal.receive(id, message)!, 'more', '', 'head', 'tail')
  let events!: ChannelEvents
  const sent: string[] = []
  const login = new Login(account, {
    async run(e) { events = e },
    async reply(m, text) { sent.push(m.id + ':' + text); return { messageId: 'r' + m.id } }
  }, { open: async () => bot }, async (_, turn) => ({ text: turn.messages.at(-1)!.text }),
  journal, new ChannelScheduler(), () => {})
  try {
    events.receive({ ...message, sender: 'other', id: '2', text: 'question' })
    events.receive({ ...message, id: '3', text: '继续' })
    events.receive({ ...message, sender: 'third', id: '4', text: 'later' })
    login.configure({ settings: { mentionSeconds: 0 } })
    await vi.waitFor(() => expect(sent).toEqual(['2:question', '3:tail', '4:later']))
  } finally { await login.stop(); journal.close(); await rm(root, { recursive: true, force: true }) }
})

it.each(['cancel', 'clear'] as const)('keeps confirmed channel parts and attributes late memory usage across %s', async action => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-channel-delivery-'))
  const journal = new ChannelJournal(root)
  const account = { provider: 'qq', appId: 'app', botId: 'a', secret: 'test', settings: { mentionSeconds: 0 } }
  const id = accountId(account)
  const bot = { botId: 'a', name: 'A', settings: { ...botSettings('direct'), channelIndependentContext: true } } as Bot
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
