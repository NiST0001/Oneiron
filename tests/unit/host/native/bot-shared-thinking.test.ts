import { mkdir, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { botSettings } from '../../../../src/shared/bots'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { perceptionContext, ReadyWindows, windowPayload, windowPlans, windowWaits, type Ticket } from '../../../../src/main/bots/perception/windows'

const member = { botId: 'me', name: '编辑', duty: '' }
function request(id: string, externalChannel = true, reading = false) {
  return JSON.stringify({ id, phase: 'direct', member, externalChannel, channelOwner: externalChannel, channelProvider: externalChannel ? 'milky' : undefined,
    group: { id, name: id, announcement: '', mode: 'free', host: 'me', members: [member] },
    reading: reading ? { mentions: [2], waitedSeconds: 0, updates: [] } : undefined,
    messages: [{ seq: 2, botId: null, name: '甲', text: id + '原文', time: 1, notice: 0,
      personId: externalChannel ? 'channel:milky:1:42' : undefined }] })
}

async function scenario(independent: boolean, run: (env: {
  runtime: Awaited<ReturnType<typeof createBotRuntime>>; hooks: Record<string, (...args: any[]) => any>
  ctx: any; release(): void; calls: { name: string; payload: any }[]
}) => Promise<void>, privateActive = false) {
  const root = await mkdtemp(join(tmpdir(), 'shared-think-'))
  try {
    await mkdir(join(root, 'runtime'))
    const model = { provider: 'fixture', id: 'test' }, settings = botSettings('cognition')
    settings.channelIndependentContext = independent
    settings.modelMemory = true
    settings.autoMemory = false
    const bot = { ...member, settings, model, cwd: root, projects: [], tools: [], embedding: {} }
    const hooks: Record<string, (...args: any[]) => any> = {}, calls: { name: string; payload: any }[] = []
    const ctx = { isIdle: () => !privateActive, sessionManager: { getBranch: () => [], getSessionId: () => 'session', getLeafId: () => null } }
    let release!: () => void
    const idle = new Promise<void>(resolve => { release = () => { privateActive = false; resolve() } })
    const session = { model, getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx }, waitForIdle: () => idle }
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return { character: [], strategy: [], social: [] }
      if (op.action === 'recentGroups') return []
      if (op.action === 'recall') return [{ id: op.query, content: op.query, revision: 1 }]
    }, join(root, 'sessions', 'bot.jsonl'), () => session as any, () => ({ getModel: () => model } as any), async task => {
      const payload = JSON.parse(task.task)
      calls.push({ name: task.name, payload })
      if (task.name === 'decision' && payload.windows) {
        expect(task.botStage?.systemPrompt).toContain('按 windows 逐个决定')
        expect(task.botStage?.systemPrompt).not.toContain('直接返回 {"endTurn":true}')
      }
      const text = task.name === 'understanding' ? JSON.stringify({ dialogue: ['核实'], waits: payload.windows?.filter((w: any) => w.room?.name === '续等').map((w: any) => ({ window: w.window, waitSeconds: 3 })) })
        : task.name === 'decision' ? JSON.stringify(payload.windows ? { windows: payload.windows.map((w: any) =>
          w.name === '静默' ? { window: w.window, endTurn: true } : { window: w.window, goal: w.name, replySeq: 2, memoryRequest: w.name + '记忆' }).reverse() }
          : { goal: payload.room?.name ?? '软件内私聊' }) : payload.decision
      return { name: task.name, status: 'completed', text }
    }, root, [], () => true)
    await runtime.extension({ on(key: string, fn: any) { hooks[key] = fn }, getActiveTools: () => [], setActiveTools() {} } as any)
    await run({ runtime, hooks, ctx, release, calls })
    await hooks.session_shutdown!()
  } finally { await rm(root, { force: true, recursive: true }) }
}

it('plans private, internal and external turns together, then returns only each owned action', () => scenario(false, async ({ runtime, hooks, ctx, release, calls }) => {
  const prompt = '私聊原文'
  await hooks.before_agent_start!({ messageType: 'user', prompt }, ctx)
  const responses = Promise.all([request('内群', false), request('外群', true, true), request('静默'), request('续等', true, true)].map(arg => runtime.group(arg, false)))
  await hooks.agent_start!({}, ctx)
  const { messages } = hooks.context!({ messages: [{ role: 'user', content: prompt, timestamp: 1 }] })
  expect(JSON.parse(messages[0].content).decision).toBe('目标：软件内私聊')
  await hooks.agent_settled!({ aborted: false }, ctx)
  release()
  expect((await responses).map(s => JSON.parse(s))).toMatchObject([{ text: '目标：内群' }, { text: '目标：外群', replySeq: 2 },
    { text: '', silence: 'pass' }, { text: '', waitSeconds: 3 }])
  expect(calls.map(c => c.name)).toEqual(['understanding', 'decision', 'group', 'group'])
  expect(calls[0]!.payload.windows).toHaveLength(5)
  expect(JSON.stringify(calls.slice(1))).not.toContain('原文')
  expect(calls.slice(2).map(c => c.payload.decision)).toEqual(['目标：内群', '目标：外群'])
}, true))

it.each([true, false])('respects independent context across two external chats (independent: %s)', independent => scenario(independent, async ({ runtime, calls }) => {
  const replies = await Promise.all(['甲', '乙'].map(name => runtime.group(request(name), false)))
  expect(replies.map(r => JSON.parse(r).text)).toEqual(['目标：甲', '目标：乙'])
  const reads = calls.filter(c => c.name === 'understanding')
  expect(reads).toHaveLength(independent ? 2 : 1)
  if (independent) expect(reads.map(c => c.payload.user)).toEqual(['甲原文', '乙原文'])
}))

it('excludes a cancelled queued window from perception and delivery', () => scenario(false, async ({ runtime, calls }) => {
  const first = runtime.group(request('保留'), false), second = runtime.group(request('撤回'), false)
  await runtime.group('撤回', true)
  expect(JSON.parse(await second).error).toBe('cancelled')
  expect(JSON.parse(await first).text).toBe('目标：保留')
  expect(JSON.stringify(calls)).not.toContain('撤回')
}))

it('keeps joint perception out of each channel extraction receipt', () => scenario(false, async ({ runtime, calls }) => {
  const responses = await Promise.all(['甲', '乙'].map(name => runtime.group(request(name), false)))
  expect(calls[0]?.payload.memorySearchResults).toHaveLength(2)
  for (const [index, name] of ['甲', '乙'].entries()) {
    const { channelMemory } = JSON.parse(responses[index]!)
    expect(channelMemory.tasks).toEqual([name + '记忆'])
    expect(channelMemory.source).toEqual({ decision: '目标：' + name })
    expect(channelMemory.memories).toHaveLength(1)
    expect(channelMemory.memories[0].content).toContain(name + '原文')
    expect(JSON.stringify(channelMemory)).not.toContain((index ? '甲' : '乙') + '原文')
  }
}))

it('cancels only the reading owned by the withdrawn window', async () => {
  const inbox = new ReadyWindows(), leader = new AbortController()
  const ticket: Ticket = { turn: JSON.parse(request('图')), controller: new AbortController() }
  inbox.add(ticket)
  const rows = inbox.collect(async item => {
    await new Promise<void>(resolve => item.controller.signal.addEventListener('abort', () => resolve()))
    item.controller.signal.throwIfAborted()
    return { recentDialogue: [] }
  }, false, leader.signal)
  inbox.cancel(ticket)
  expect(await rows).toEqual([])
  expect(leader.signal.aborted).toBe(false)
  expect(ticket.error).toBeUndefined()
})

it('keeps a peer read usable after leader cancellation', async () => {
  const inbox = new ReadyWindows(), leader = new AbortController()
  const ticket: Ticket = { turn: JSON.parse(request('图')), controller: new AbortController() }
  inbox.add(ticket)
  const rows = inbox.collect(async () => {
    leader.abort()
    return { recentDialogue: ['图'] }
  }, false, leader.signal)
  await expect(rows).rejects.toMatchObject({ name: 'AbortError' })
  expect(ticket.controller.signal.aborted).toBe(false)
  expect(ticket.error).toBeUndefined()
  await expect(ticket.reading).resolves.toEqual({ recentDialogue: ['图'] })
})

it('withdraws a wait after a follow-up without changing unrelated windows', async () => {
  const { groupContext } = await import('../../../../src/main/bots/groups/context')
  const { room } = await groupContext(JSON.parse(request('群', true, true)), true)
  const inputs = [{ room, recentDialogue: [] }, { room, recentDialogue: [] }]
  const waits = new Map([[1, 5], [2, 8]])
  windowWaits('{"waits":[{"window":1,"waitSeconds":0}]}', inputs, waits)
  windowWaits('{"dialogue":["已核实"]}', inputs, waits)
  const plans = windowPlans('{"windows":[{"window":1,"goal":"回复"}]}', 2, false, waits)
  expect(plans[0]?.output).toBe('目标：回复')
  expect(plans[1]?.waitSeconds).toBe(8)
  windowWaits('{"waits":[]}', inputs, waits)
  expect(waits.size).toBe(0)
})

it('numbers attachments separately from reply IDs and excludes source content from decision targets', () => {
  const image = { type: 'image' as const, mimeType: 'image/png', data: 'image' }
  const result = windowPayload([{ recentDialogue: [], user: '甲', images: [image, image] },
    { recentDialogue: ['乙'], images: [image], native: [image] }])
  expect(result.windows.map(w => w.imageIds)).toEqual([[1, 2], [3]])
  expect(result.windows[1]?.nativeIds).toEqual([1])
  expect(result.targets.map(target => target.imageIds)).toEqual([[1, 2], [3]])
  expect(JSON.stringify(result.targets)).not.toMatch(/甲|乙|"image"|nativeIds/)
  const mixed = [{ recentDialogue: [], pictures: [image, image], images: [] }, { recentDialogue: [], images: [image] }]
  expect(windowPayload(mixed).targets.map(t => t.imageIds)).toEqual([[1, 2], [3]])
  expect(windowPayload(mixed).windows.map(t => t.imageIds)).toEqual([[], [1]])
  const text = windowPayload(mixed, false)
  expect(text.pictures).toEqual([])
  expect(JSON.stringify(text.targets)).not.toMatch(/imageIds|imageSources/)
})

it('reuses timed dialogue and keeps attachment ownership across text and image reviews', async () => {
  const { groupContext } = await import('../../../../src/main/bots/groups/context')
  const { room, recent } = await groupContext(JSON.parse(request('群', true, true)), true)
  const image = { type: 'image' as const, mimeType: 'image/png', data: 'image' }
  const source = { attachment: 3, seq: 2, id: recent[0]!.id }
  room.imageSources = [source]
  room.nativeSources = [{ ...source, attachment: 1 }]
  const input = { room, recentDialogue: recent, user: '仅检索', images: [image], native: [image] }
  for (const inputs of [[input], [input, { recentDialogue: [], user: '私聊' }]]) {
    const context = perceptionContext(inputs, true)
    const read = (show: boolean) => {
      const payload = context.observe(show)
      return 'windows' in payload ? payload.windows[0]! : payload
    }
    const first = read(true), text = read(false)
    expect(first).not.toHaveProperty('user')
    expect(first.recentDialogue[0]).toMatchObject({ time: expect.stringContaining('星期') })
    expect(text.recentDialogue).toBe(first.recentDialogue)
    expect(text.room?.imageSources).toBeUndefined()
    expect(text.room?.nativeSources).toEqual(room.nativeSources)
    expect(read(true).room?.imageSources).toEqual([source])
    expect(context.decide(new Map())).not.toHaveProperty('recentDialogue')
    expect(JSON.stringify(context.decide(new Map()))).not.toContain('群原文')
  }
  expect(recent[0]?.time).toBe(1)
  expect(perceptionContext([{ recentDialogue: [], user: '计划' }], false, true).observe(false)).toMatchObject({ wakeIntent: '计划' })
})

it('keeps missing or conflicting decisions local to that slot', () => {
  const plans = windowPlans('{"windows":[{"window":1,"goal":"甲"},{"window":2,"goal":"乙"},{"window":2,"endTurn":true}]}', 3, false, new Map())
  expect(plans[0]?.output).toBe('目标：甲')
  expect(plans.slice(1).every(p => p.formatError)).toBe(true)
})
