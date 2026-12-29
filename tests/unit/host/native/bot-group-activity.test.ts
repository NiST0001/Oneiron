import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { duplexPair } from 'node:stream'
import { SettingsManager, type AgentSession, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { expect, it, vi } from 'vitest'
import { attachPolicyOwnerPipe, connectPermissionRuntimeChannel } from '../../../../src/host/policy-pipe'
import { groupBot } from '../../../../src/main/agent/agent-bridge/bot-reflection'
import { runDesktopCommand } from '../../../../src/main/agent/desktop-commands'
import { createSubagentRunner, emptyUsage } from '../../../../src/main/agent/subagents'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import type { GroupProgress, GroupTurn } from '../../../../src/main/bots/groups'
import { groupActivity, type GroupCommand } from '../../../../src/main/bots/groups/activity'
import { prepareMessages } from '../../../../src/main/bots/groups/context'
import { GroupUsage } from '../../../../src/main/bots/groups/usage'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import type { UsageReceipt } from '../../../../src/main/bots/feedback/usage'
import { botSettings, type Bot } from '../../../../src/shared/bots'

const create = vi.hoisted(() => vi.fn())
vi.mock('@earendil-works/pi-coding-agent', async original => ({
  ...await original<typeof import('@earendil-works/pi-coding-agent')>(),
  createAgentSession: create,
  DefaultResourceLoader: class { async reload() {} }
}))
const member = { botId: 'b', name: '编辑', duty: '' }
const turn: GroupTurn = { id: 'turn', phase: 'direct', member, messages: [],
  group: { id: 'group', name: '小组', announcement: '', mode: 'free', host: 'b', members: [member] } }

it('routes interleaved FD3 progress by command id through cancellation and final receipts', async () => {
  const [a, b] = duplexPair()
  const session = { sessionId: 'sid', sessionFile: '/fixture/s' } as AgentSession
  const bot = { cwd: '/fixture', sessionPath: session.sessionFile, settings: botSettings('cognition') } as Bot
  const pipe = attachPolicyOwnerPipe(a, { cwd: bot.cwd, assertCurrent() {}, store: {} as never, questions: vi.fn() })
  const client = { getState: async () => session }
  const bridge = { assertHistoryAvailable() {}, backendStillOwned: () => true, backendKeysBySessionPath: new Map(),
    backendPool: new Map([[bot.sessionPath, { phase: 'running', client, sessionPath: session.sessionFile }]]),
    policyPipes: new Map([[client, pipe]]) } as unknown as Parameters<typeof groupBot>[0]
  let stopTurn!: (id: string) => void
  const stopped = new Promise<string>(resolve => { stopTurn = resolve })
  const handler: GroupCommand = async (argument, stop, report) => {
    if (stop) { stopTurn(argument); return '' }
    const { id } = JSON.parse(argument)
    report!({ text: id })
    await stopped
    report!({ tool: 'read' })
    return JSON.stringify({ text: id, usage: { tokens: 2, cost: 0.125 } })
  }
  const peer = connectPermissionRuntimeChannel(b, (request, progress) =>
    runDesktopCommand(session, request, undefined, undefined, undefined, undefined, handler, progress))
  try {
    await Promise.all([pipe.ready, peer.ready])
    const cancel = new AbortController(), events: GroupProgress[] = [], other: GroupProgress[] = []
    const first = groupBot(bridge, bot, turn, cancel.signal, event => { events.push(event); cancel.abort() })
    const second = groupBot(bridge, bot, { ...turn, id: 'other' }, new AbortController().signal, event => other.push(event))
    expect(await stopped).toBe('turn')
    expect(await first).toEqual({ text: 'turn', usage: { tokens: 2, cost: 0.125 } })
    expect(await second).toMatchObject({ text: 'other' })
    expect(events).toEqual([{ text: 'turn' }])
    expect(other).toEqual([{ text: 'other' }, { tool: 'read' }])
  } finally {
    await peer.channel.shutdown()
    await pipe.confirmProcessExit()
    b.destroy()
  }
})

it.each([true, false])('passes source images to perception and visual thinking only, meters each stage once and streams public fields (priced: %s)', async priced => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-member-'))
  try {
    const image = join(root, 'a.png'), file = join(root, 'notes.md')
    await Promise.all([mkdir(join(root, 'runtime')), writeFile(image, 'image-bytes'), writeFile(file, 'file-body')])
    const model = { provider: 'fixture', id: 'one', input: ['text', 'image'] }
    const bot = { ...member, settings: { ...botSettings('cognition'), contextTurns: 1 }, model, cwd: root, tools: [], embedding: {} }
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
    const session = () => ({ model, settingsManager: SettingsManager.inMemory(), getActiveToolNames: () => [],
      getAllTools: () => [], agent: { state: { tools: [] } }, extensionRunner: { createCommandContext: () => ctx } } as unknown as AgentSession)
    const models = () => ({ getModel: () => model, getAvailableSnapshot: () => [model] } as unknown as ModelRuntime)
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
      if (op.action === 'recall') return []
    }, join(root, 'sessions', 'bot.jsonl'), session, models, createSubagentRunner(session, models, root, root), root, [], () => true)
    const appendUsage = vi.fn()
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {}, appendUsage } as any)
    const prompts: { text: string; images?: unknown[] }[] = []
    const results = ['{"memoryIds":[]}', '{"goal":"private plan"}', '公开回复', '[]']
    const usage = emptyUsage()
    usage.totalTokens = 7; usage.cost.total = 0.125
    const sample = priced ? usage : { ...usage, cost: undefined }
    create.mockImplementation(async () => {
      const index = prompts.length
      let send!: (event: unknown) => void
      const message = { role: 'assistant', provider: 'openai', api: 'openai-responses', model: 'fixture', usage, stopReason: 'stop',
        content: [{ type: 'thinking', thinking: 'private reasoning', thinkingSignature: JSON.stringify({ type: 'reasoning',
          id: 'r', summary: [{ type: 'summary_text', text: index === 2 ? '公开摘要' : 'private summary' }] }) }, { type: 'text', text: results[index] ?? '' }] }
      return { session: { agent: {}, messages: [message], getLastAssistantText: () => results[index],
        subscribe(listener: typeof send) { send = listener; return () => {} }, async abort() {}, dispose() {},
        async prompt(text: string, options: { images?: unknown[] }) {
          prompts.push({ text, images: options.images })
          const delta = (type: string, delta: string) => send({ type: 'message_update', message, assistantMessageEvent: { type, delta } })
          delta('thinking_delta', 'private reasoning')
          if (index === 2) {
            send({ type: 'tool_execution_start', toolName: 'read', toolCallId: 't', args: { path: 'private' } })
            send({ type: 'tool_execution_end', toolName: 'read', toolCallId: 't', result: 'private' })
            send({ type: 'compaction_end', result: { usage: sample } })
            delta('text_delta', '公开'); delta('text_delta', '回复')
          } else delta('text_delta', 'private stage')
          if (index === 4) {
            send({ type: 'message_end', message: { ...message, usage: sample } })
            throw new Error('stage failed')
          }
          send({ type: 'message_end', message })
        } } }
    })
    const messages = await prepareMessages([{ seq: 2, botId: null, text: '请看', time: 1, notice: 0, name: '',
      quote: { seq: 1, name: '编辑', text: '引文' }, attachments: [
        { kind: 'image', mimeType: 'image/png', name: 'a.png', path: image }, { kind: 'text', name: 'notes.md', path: file }
      ] }])
    const request = JSON.stringify({ ...turn, messages })
    expect(request).toContain('file-body')
    expect(request).not.toContain(Buffer.from('image-bytes').toString('base64'))
    await rm(file)
    const events: GroupProgress[] = []
    const reply = JSON.parse(await runtime.group(request, false, event => events.push(event)))
    expect(reply.text).toBe('公开回复')
    expect(reply.usage).toEqual(priced ? { tokens: 35, cost: 0.625 } : { tokens: 35, cost: 0.5, partial: true })
    expect(appendUsage.mock.calls[2]![0]).toEqual({ kind: 'bot_group', provider: 'fixture', model: 'one',
      usage: { ...usage, totalTokens: 14, cost: { ...usage.cost, total: priced ? 0.25 : 0.125 } } })
    expect(appendUsage.mock.calls.map(([r]) => r.kind)).toEqual(['bot_understanding', 'bot_decision', 'bot_group', 'bot_memory'])
    const images = [{ type: 'image', mimeType: 'image/png', data: Buffer.from('image-bytes').toString('base64') }]
    expect(prompts.map(p => p.images)).toEqual([images, images, undefined, undefined])
    expect(prompts[2]!.text).not.toMatch(/引文|file-body/)
    expect(JSON.parse(prompts[0]!.text).user).toMatch(/引文[\s\S]*file-body/)
    expect(events.filter(e => e.text || e.thinking || e.tool !== undefined)).toEqual([
      { tool: 'read' }, { tool: '' }, { text: '公开' }, { text: '回复' }, { thinking: '公开摘要' }])
    expect(events.map(e => e.stage)).toEqual(expect.arrayContaining(['understanding', 'decision', 'action', 'thinking', 'replying', 'memory']))
    expect(JSON.stringify(events)).not.toContain('private')
    const failed = JSON.parse(await runtime.group(request, false))
    expect(failed.error).toContain('stage failed')
    expect(failed.usage).toEqual(priced ? { tokens: 7, cost: 0.125 } : { tokens: 7 })
    expect(appendUsage.mock.calls[4]![0].usage).toEqual(priced ? usage : { ...emptyUsage(), totalTokens: 7 })
  } finally { await rm(root, { force: true, recursive: true }) }
})

it('distinguishes quoted zero from missing prices across stages and direct memory receipts', () => {
  const activity = groupActivity(turn, new AbortController().signal)
  const free = { ...emptyUsage(), totalTokens: 3 }
  expect(activity.usage).toBeUndefined()
  activity.record(free)
  expect(activity.usage).toEqual({ tokens: 3, cost: 0 })
  activity.record({ ...free, cost: { ...free.cost, total: NaN } })
  expect(activity.usage).toEqual({ tokens: 6, cost: 0, partial: true })
  const other = groupActivity(turn, new AbortController().signal)
  other.record(free, 'unknown')
  other.record(free, 'known')
  expect(other.usage).toEqual({ tokens: 6, cost: 0, partial: true })
})

it('attributes action and memory receipts to the same delivery and member with matching price coverage', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-usage-'))
  const journal = new ChannelJournal(root), db = new DatabaseSync(':memory:')
  try {
    db.exec("CREATE TABLE rooms(id TEXT PRIMARY KEY); INSERT INTO rooms VALUES('group')")
    const groups = new GroupUsage(db)
    const message = { id: 'm', kind: 'group' as const, conversation: 'room', sender: 'a', text: 'hello' }
    const seq = journal.receive('account', message)!
    const record = (usage: UsageReceipt) => {
      groups.record('group', seq, 1, member.botId, usage)
      journal.record(seq, 'account', message, usage)
    }
    record({ tokens: 2 })
    record({ tokens: 3 })
    expect(journal.activity('account')[0]).toMatchObject({ tokens: 5, cost: null, partial: 0 })
    record({ tokens: 4, cost: 0 })
    record({ tokens: 1, cost: 0.25, partial: true })
    journal.record(seq, 'account', { ...message, sender: 'other' }, { tokens: 50, cost: 10 })
    expect(journal.activity('account')[0]).toMatchObject({ tokens: 10, cost: 0.25, partial: 1 })
    expect(groups.summary('group').members).toEqual([{ botId: member.botId, tokens: 10, cost: 0.25, partial: true }])
  } finally {
    journal.close()
    db.close()
    await rm(root, { force: true, recursive: true })
  }
})

it('hides a continuation request split across streaming deltas', () => {
  const events: GroupProgress[] = []
  const observer = groupActivity({ ...turn, phase: 'discuss' }, new AbortController().signal, e => events.push(e)).observer('action')!
  for (const delta of [' [[CON', 'TINUE]]', '\n', '请核对', '数据']) {
    observer.event({ type: 'message_update', message: { role: 'assistant' }, assistantMessageEvent: { type: 'text_delta', delta } })
  }
  expect(events.map(e => e.text).join('')).toBe('请核对数据')
})

it('keeps split pass markers and late events out of a free discussion', () => {
  const events: GroupProgress[] = []
  const observer = groupActivity({ ...turn, phase: 'discuss' }, new AbortController().signal, e => events.push(e)).observer('action')!
  const emit = (delta: string) => observer.event({ type: 'message_update', message: { role: 'assistant' }, assistantMessageEvent: { type: 'text_delta', delta } })
  emit('[['); emit('PASS'); emit(']]')
  observer.finish('completed')
  emit('late')
  expect(events.some(e => e.text)).toBe(false)
})
