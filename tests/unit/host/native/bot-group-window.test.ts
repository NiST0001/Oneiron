import { mkdtemp, mkdir, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { emptyUsage } from '../../../../src/main/agent/subagents'
import { BotGroups } from '../../../../src/main/bots/groups'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { botSettings, type Bot, type BotTurnEntry } from '../../../../src/shared/bots'

it.each(['direct', 'cognition'] as const)('shares the %s window and one extraction clock across private and group turns', async mode => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-window-'))
  const model = { provider: 'fixture', id: 'test' }, settings = botSettings(mode)
  settings.contextTurns = 3
  settings.memoryProfile.model = model
  const bot = { botId: 'a', name: '编辑', status: 'active', settings, cwd: root, model, tools: [], embedding: {} } as unknown as Bot
  const branch: any[] = []
  const ctx = { isIdle: () => true, sessionManager: { getBranch: () => branch, getSessionId: () => 'sid',
    getLeafId: () => branch.at(-1)?.id ?? null } }
  const hooks: Record<string, (...args: any[]) => any> = {}
  const extracted: BotTurnEntry[][] = [], prompts: any[] = []
  let runtime!: Awaited<ReturnType<typeof createBotRuntime>>
  const groups = new BotGroups(root, async () => bot, async (_, turn) => JSON.parse(await runtime.group(JSON.stringify(turn), false)))
  async function start() {
    runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'recentGroups') return groups.recentGroups('a', settings.contextTurns, op.except)
      if (op.action === 'workers') return {}
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
      if (op.action === 'recall') return []
      if (op.action === 'retain') { extracted.push(op.entries); return { meter: [] } }
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ model, getActiveToolNames: () => [],
      extensionRunner: { createCommandContext: () => ctx } } as any), () => ({ getModel: () => model } as any), async task => {
      const payload = JSON.parse(task.task)
      if (task.name === 'understanding' || (mode === 'direct' && task.name === 'group')) prompts.push(payload)
      if (task.name === 'memory') extracted.push(payload.turn)
      return { name: task.name, status: 'completed', text: task.name === 'group' ? '答复' + prompts.at(-1).room.name
        : task.name === 'memory' ? '[]' : task.name === 'decision' ? '{"goal":"核对"}' : '{"dialogue":["核对"]}' }
    }, root, [], () => true)
    await runtime.extension({ on: (key: string, fn: any) => { hooks[key] = fn }, getActiveTools: () => [], setActiveTools() {} } as any)
  }
  async function privateTurn(prompt: string) {
    const user = { role: 'user', timestamp: Date.now(), content: prompt }
    await hooks.before_agent_start!({ messageType: 'user', prompt }, ctx)
    await hooks.agent_start!({}, ctx)
    const { messages } = hooks.context!({ messages: [...branch.map(e => e.message), user] })
    const id = String(branch.length)
    branch.push({ id: 'u' + id, type: 'message', parentId: null, message: user },
      { id: 'a' + id, type: 'message', parentId: 'u' + id, message: { role: 'assistant', timestamp: Date.now(),
        content: [{ type: 'text', text: '私聊答复' }], usage: emptyUsage(), stopReason: 'stop' } })
    await hooks.agent_settled!({ aborted: false }, ctx)
    return JSON.stringify(messages)
  }
  try {
    await mkdir(join(root, 'runtime'))
    await start()
    await privateTurn('私聊原文')
    await hooks.session_shutdown!()
    for (const name of ['甲群', '乙群']) {
      await start()
      const { id } = groups.save({ name, announcement: '', mode: 'free', host: 'a',
        members: [{ botId: 'a', name: bot.name, duty: '' }] }, [bot])
      groups.send(id, name + '原文')
      await vi.waitFor(() => expect(groups.read(id).runningMode).toBeUndefined(), { interval: 2 })
      expect(groups.read(id).messages.map(m => m.text)).toEqual([name + '原文', '答复' + name])
      await hooks.session_shutdown!()
      if (name === '甲群') expect(extracted).toEqual([])
    }
    expect(prompts.at(-1).recentDialogue.slice(0, 4)).toMatchObject([
      { source: '私聊', text: '私聊原文' }, { source: '私聊', text: '私聊答复' },
      { source: '群聊：甲群', text: '甲群原文' }, { source: '群聊：甲群', id: 'self', text: '答复甲群' }
    ])
    expect(extracted.map(batch => batch.map(m => m.text))).toEqual([['私聊原文', '私聊答复',
      '【群聊：甲群】甲群原文', '答复甲群', '【群聊：乙群】乙群原文', '答复乙群']])
    await start()
    const next = await privateTurn('现在呢')
    expect(next).not.toContain('私聊原文')
    const recent = mode === 'direct' ? next : JSON.stringify(prompts.at(-1).recentDialogue)
    expect(recent).toContain('答复甲群')
    expect(recent).toContain('答复乙群')
    if (mode === 'cognition') expect(next).not.toMatch(/甲群|乙群/)
    expect(branch).toHaveLength(4)
    expect(await runtime.compact()).toContain('记忆提炼完成')
    expect(extracted[1]!.map(m => m.text)).toEqual(['现在呢', '私聊答复'])
    expect(await privateTurn('重置后')).not.toMatch(/甲群|乙群|现在呢/)
    await hooks.session_shutdown!()
  } finally {
    await groups.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})
