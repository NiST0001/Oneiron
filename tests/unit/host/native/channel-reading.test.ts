import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import type { ChannelSettings } from '../../../../src/shared/desktop-protocol/bot-channels'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents, IncomingText } from '../../../../src/main/bots/channels/adapter'
import { channelPersonId } from '../../../../src/main/bots/channels/identity'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { sharedWindow } from '../../../../src/main/bots/perception/shared-window'
import type { GroupRunner, GroupTurn } from '../../../../src/main/bots/groups'

// Advance the promise-based reading delay on the same clock as the group timers.
vi.mock('node:timers/promises', async importOriginal => {
  const timers = await importOriginal<typeof import('node:timers/promises')>()
  function delay(ms: number, value: unknown, options?: { signal?: AbortSignal }) {
    if (!vi.isFakeTimers()) return timers.setTimeout(ms, value, options)
    return new Promise((resolve, reject) => {
      const signal = options?.signal
      signal?.throwIfAborted()
      const abort = () => { clearTimeout(timer); reject(signal?.reason) }
      const timer = setTimeout(() => { signal?.removeEventListener('abort', abort); resolve(value) }, ms)
      signal?.addEventListener('abort', abort, { once: true })
    })
  }
  return { ...timers, setTimeout: delay }
})

const key = { provider: 'onebot12', appId: '123' }
const target = { ...key, room: '9' }
async function setup(download?: Promise<void>, run?: (turn: GroupTurn, yolo?: () => boolean) => Awaited<ReturnType<GroupRunner>>) {
  const root = await mkdtemp(join(tmpdir(), 'channel-reading-'))
  const bot = { botId: 'a', name: 'Bot', status: 'active', settings: botSettings('direct') } as Bot
  const turns: GroupTurn[] = []
  const downloads: string[] = []
  const reply = vi.fn(async (_message: IncomingText) => ({ messageId: 'reply-' + turns.length }))
  let events!: ChannelEvents
  const service = new BotChannels(root, { list: async () => [{ botId: bot.botId, name: bot.name, status: bot.status, mode: bot.settings.mode }], open: async () => bot },
    async (_, turn, _signal, _progress, yolo) => { turns.push(turn); return run ? run(turn, yolo) : { text: 'response' } },
    { onebot12: () => ({ async run(e) { events = e; e.state('online') }, reply,
      async withMedia(items, _, use) {
        const names = items.map(m => m.name)
        downloads.push(...names)
        await download
        return use(names)
      } }) })
  await service.update('a', { ...key, secret: '' })
  return { service, turns, reply, bot, downloads,
    change: (settings: Partial<ChannelSettings> | null, room = '9') => service.update('a', { ...key, preferences: { room, settings } }),
    emit: (id: string, patch: Partial<IncomingText> = {}) => events.receive({ kind: 'group', sender: '42', nickname: 'Lee',
      conversation: '9', text: id, id, optionalReply: true, ...patch }),
    async close() { await service.shutdown(); await rm(root, { recursive: true, force: true }) } }
}

it('reads the agent’s external YOLO setting for both private and group tools', async () => {
  const checks: (() => boolean)[] = []
  const { service, change, emit, close, reply } = await setup(undefined, (_, yolo) => {
    checks.push(yolo!)
    return { text: 'ok' }
  })
  try {
    await change({ mentionSeconds: 0 })
    emit('private', { kind: 'direct', conversation: '42', optionalReply: false })
    emit('group', { optionalReply: false })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(2))
    const states = () => checks.map(read => read())
    expect(states()).toEqual([false, false])
    service.setAccess('other', true, '')
    expect(states()).toEqual([false, false])
    service.setAccess('a', true, '')
    expect(states()).toEqual([true, true])
    service.setAccess('a', false, '')
    expect(states()).toEqual([false, false])
  } finally { await close() }
})

function expectSharedBatch(service: BotChannels, bot: Bot, turn: GroupTurn, triggerSeq: number,
  inputs: [string, string][], answer: string) {
  const history = service.recentChannels(bot).filter(topic => topic.id === turn.group.id)
  expect(history).toHaveLength(1)
  const window = sharedWindow([], 0, 0, bot.settings, history, bot.botId)
  expect(window.keys).toEqual([`group:${turn.group.id}:${triggerSeq * 2}`])
  expect(window.recent.map(m => [m.id, m.text])).toEqual([
    ...inputs.map(([sender, text]) => [channelPersonId(key, { kind: 'group', conversation: target.room, sender }), text]),
    ['self', answer]
  ])
}

it('lets the agent extend reading repeatedly without reviewing its final reply', async () => {
  const { change, emit, close, turns, reply } = await setup(undefined, turn => {
    const waited = turn.reading!.waitedSeconds
    emit('more-' + waited)
    return waited < 3 ? { text: '', waitSeconds: waited + 1 } : { text: 'answer' }
  })
  try {
    await change({ mode: 'read', mentionSeconds: 0 })
    vi.useFakeTimers()
    emit('question', { optionalReply: false })
    await vi.advanceTimersByTimeAsync(2999)
    expect(reply).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(turns.map(t => t.reading?.waitedSeconds)).toEqual([0, 1, 3])
    expect(turns[2]?.messages.at(-1)?.text).toBe('question')
    expect(turns[2]?.reading?.updates.map(m => m.text)).toEqual(['more-0', 'more-1'])
    expect(reply).toHaveBeenCalledOnce()
  } finally { vi.useRealTimers(); await close() }
})

it('claims eligible follow-ups once, including media, while another room remains independent', async () => {
  const { change, emit, close, turns, reply, service, downloads, bot } = await setup(undefined, turn =>
    turn.messages.at(-1)?.text === 'question' && !turn.reading?.waitedSeconds
      ? { text: '', waitSeconds: 2 } : { text: 'answer' })
  try {
    await change({ mode: 'auto', mergeSeconds: 0, mentionSeconds: 0 })
    await change({ mode: 'auto', mergeSeconds: 0 }, '10')
    vi.useFakeTimers()
    emit('question', { optionalReply: false })
    await vi.advanceTimersByTimeAsync(0)
    emit('photo', { sender: '43', media: [{ mime: 'image/png', name: 'pic.png', url: '' }] })
    emit('other', { conversation: '10' })
    await vi.advanceTimersByTimeAsync(1000)
    expect(reply).toHaveBeenCalledOnce()
    await vi.advanceTimersByTimeAsync(10000)
    expect(turns.map(t => t.messages.at(-1)?.text)).toEqual(['question', 'other', 'question'])
    expect(turns[2]?.reading?.updates.map(m => m.text)).toEqual(['photo'])
    expect(turns[2]?.reading?.mediaSeq).toContain(turns[2]?.reading?.updates[0]?.seq)
    expect(turns[2]?.channelBatch).toHaveLength(2)
    expect(downloads).toEqual(['pic.png'])
    expect(reply).toHaveBeenCalledTimes(2)
    expect(service.readGroup('a', { ...target, operation: 'recent' })).toMatchObject({
      messages: [{ state: 'sent' }, { state: 'merged' }] })
    expectSharedBatch(service, bot, turns[2]!, 1, [['42', 'question'], ['43', 'photo']], '【回复 #2 channel:napcat:123:42】answer')
  } finally { vi.useRealTimers(); await close() }
})

it.each(['block', 'mention'])('keeps an earlier mention when the queued last sender loses eligibility: %s', async reason => {
  let release!: () => void
  const { change, emit, close, reply, service, downloads } = await setup(new Promise<void>(resolve => { release = resolve }))
  try {
    await change({ mode: 'auto', mentionSeconds: 1 })
    vi.useFakeTimers()
    emit('question', { optionalReply: false })
    emit('extra', { sender: '43', media: [{ mime: 'image/png', name: 'extra.png', url: '' }] })
    await vi.advanceTimersByTimeAsync(1000)
    vi.useRealTimers()
    expect(downloads).toEqual(['extra.png'])
    if (reason === 'block') await service.update('a', { ...key, block: { kind: 'user', id: '43', enabled: true } })
    else await change({ mode: 'mention' })
    release()
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    expect(reply.mock.calls[0]?.[0]).toMatchObject({ id: 'question', sender: '42' })
  } finally { vi.useRealTimers(); release(); await close() }
})

it('keeps a direct quote in the prompt without bringing later journal messages into that turn', async () => {
  const { service, emit, close, turns, reply, bot } = await setup()
  try {
    const direct = { kind: 'direct', conversation: '42', optionalReply: false } as const
    emit('first', direct)
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    emit('second', { ...direct, quoteId: 'reply-1' })
    emit('later', direct)
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(3))
    const turn = turns[1]!, context = await groupContext(turn)
    expect(context.user.text).toContain('Bot：response')
    const window = sharedWindow([], 0, 0, bot.settings, service.recentChannels(bot), 'a', undefined, { turn, context })
    expect(window.recent.map(m => m.text)).toEqual(['first', 'response'])
  } finally { await close() }
})

it('reads a whole room without inference, resolves a quote and replaces shared duplicates', async () => {
  const { service, change, emit, close, turns, reply, bot } = await setup()
  try {
    await change({ mode: 'read', mentionSeconds: 0 })
    emit('original')
    emit('another', { sender: '43', nickname: 'Kim' })
    emit('not-here', { conversation: '10' })
    expect(turns).toHaveLength(0)
    expect(service.readGroup('a', { operation: 'list' })).toMatchObject([target])
    expect(service.readGroup('b', { operation: 'list' })).toEqual([])
    emit('question', { optionalReply: false, quoteId: 'original' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    const turn = turns[0]!
    expect(turn.messages.map(m => m.text)).toEqual(['original', 'another', 'question'])
    expect(turn.messages[1]?.name).toBe('Kim (43)')
    expect(turn.messages.at(-1)?.quote?.text).toBe('original')
    emit('again', { optionalReply: false, quoteId: 'reply-1' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(2))
    const second = turns[1]!
    expect(second.messages.at(-1)?.quote).toMatchObject({ text: 'response', seq: second.messages.at(-2)?.seq })
    const context = await groupContext(second)
    const window = sharedWindow([], 0, 0, bot.settings, service.recentChannels(bot), 'a', undefined, { turn: second, context })
    expect(window.recent.filter(m => m.text === 'response')).toHaveLength(1)
    expect(window.recent.some(m => m.text === 'another')).toBe(true)
    await change({ mode: 'silent' })
    emit('silent', { optionalReply: false })
    expect(service.readGroup('a', { ...target, operation: 'search', query: 'silent' })).toMatchObject({ messages: [{ state: 'observed' }] })
    await change({ proactiveRead: false })
    expect(() => service.readGroup('a', { ...target, operation: 'recent' })).toThrow()
    expect(reply).toHaveBeenCalledTimes(2)
    await change(null)
    emit('mention-only')
    expect(service.readGroup('a', { ...target, operation: 'search', query: 'mention-only' })).toMatchObject({ messages: [] })
  } finally { await close() }
})

it('limits automatic participation to one batch and filters attachments before downloading', async () => {
  const { change, emit, close, turns, reply, downloads } = await setup()
  try {
    const media = ['image/png', 'audio/wav'].map(mime => ({ mime, name: mime, url: '' }))
    await change({ mode: 'read' })
    emit('look', { media })
    await change({ mode: 'auto', audio: false, mergeSeconds: 2 })
    vi.useFakeTimers()
    emit('first', { media })
    await vi.advanceTimersByTimeAsync(800)
    emit('second')
    await vi.advanceTimersByTimeAsync(800)
    emit('last')
    await vi.advanceTimersByTimeAsync(399)
    expect(turns).toHaveLength(0)
    await vi.advanceTimersByTimeAsync(1)
    expect(downloads).toEqual(['image/png'])
    expect(reply).toHaveBeenCalledOnce()
    emit('cancel')
    vi.useRealTimers()
    await change({ mode: 'silent' })
    expect(turns).toHaveLength(1)
  } finally { vi.useRealTimers(); await close() }
})

it('records cooldown arrivals immediately even when the merge delay outlasts cooldown', async () => {
  const { change, emit, close, turns, downloads, service } = await setup()
  try {
    await change({ mode: 'auto', cooldownSeconds: 1, mergeSeconds: 3, mentionSeconds: 0 })
    vi.useFakeTimers()
    emit('mention', { optionalReply: false })
    await vi.advanceTimersByTimeAsync(0)
    emit('quiet', { media: [{ mime: 'image/png', name: 'quiet.png', url: '' }] })
    expect(service.readGroup('a', { ...target, operation: 'recent' })).toMatchObject({
      messages: [{ state: 'sent' }, { state: 'observed' }] })
    await vi.advanceTimersByTimeAsync(3000)
    expect(turns).toHaveLength(1)
    expect(downloads).toEqual([])
  } finally { vi.useRealTimers(); await close() }
})

it('applies a shorter merge delay to an already waiting room', async () => {
  const { change, emit, close, reply } = await setup()
  try {
    await change({ mode: 'auto', mergeSeconds: 30 })
    emit('queued')
    await change({ mergeSeconds: 0 })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
  } finally { await close() }
})

it('refreshes merged speakers, quotes and media after a block or settings change during download', async () => {
  let release!: () => void
  const { change, emit, close, service, downloads, turns, reply } = await setup(new Promise<void>(resolve => { release = resolve }))
  try {
    await change({ mode: 'auto', mentionSeconds: 0 })
    emit('hidden', { media: [{ mime: 'image/png', name: 'hidden.png', url: '' }] })
    emit('question', { optionalReply: false, sender: '43', quoteId: 'hidden',
      media: [{ mime: 'audio/wav', name: 'question.wav', url: '' }] })
    await vi.waitFor(() => expect(downloads).toEqual(['hidden.png', 'question.wav']))
    await service.update('a', { ...key, block: { kind: 'user', id: '42', enabled: true } })
    await change({ audio: false })
    release()
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    expect(turns[0]?.messages.map(m => m.text)).toEqual(['question'])
    expect(turns[0]?.messages[0]?.quote).toBeUndefined()
    expect(turns[0]?.mediaFiles).toBeUndefined()
  } finally { release(); await close() }
})

it('merges different speakers, prioritizes a mention, and leaves queued work recoverable', async () => {
  const { change, emit, close, turns, reply, service, bot } = await setup()
  try {
    await change({ mode: 'auto', cooldownSeconds: 30, mentionSeconds: 0 })
    emit('one')
    emit('two', { sender: '43' })
    emit('three', { optionalReply: false, sender: '44' })
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    expect(turns[0]?.messages.map(m => m.text)).toEqual(['one', 'two', 'three'])
    expect(reply.mock.calls[0]?.[0]).toMatchObject({ sender: '44', id: 'three' })
    expect(service.readGroup('a', { ...target, operation: 'recent' })).toMatchObject({
      messages: [{ state: 'merged' }, { state: 'merged' }, { state: 'sent' }] })
    expectSharedBatch(service, bot, turns[0]!, 3, [['42', 'one'], ['43', 'two'], ['44', 'three']], '【回复 #6 channel:napcat:123:44】response')
    await change({ mergeSeconds: 0 })
    emit('cooldown')
    await vi.waitFor(async () => expect((await service.update('a'))[0]?.activity[0]?.state).toBe('observed'))
    expect(turns).toHaveLength(1)
    await change({ mergeSeconds: 3, cooldownSeconds: 0 })
    emit('queued')
    const [row] = await service.update('a', key)
    expect(row?.pending).toHaveLength(1)
  } finally { await close() }
})
