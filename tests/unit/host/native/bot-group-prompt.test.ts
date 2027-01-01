import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { emptyUsage } from '../../../../src/main/agent/subagents'
import type { SubagentTask } from '../../../../src/main/agent/subagents'
import type { GroupTurn } from '../../../../src/main/bots/groups'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { botSettings, type BotTurnEntry } from '../../../../src/shared/bots'

const member = { botId: 'a', name: '编辑#2', duty: '核对台词' }
const peer = { botId: 'b', name: '导演', duty: '统筹' }
const turn: GroupTurn = { id: 't', phase: 'discuss', round: 2, member,
  group: { id: 'g', name: '剧组', mode: 'free', rounds: 0, announcement: '短片', host: 'b', members: [member, peer] },
  messages: [
    { seq: 1, time: 1, botId: null, name: '', text: '上轮提问', notice: 0 },
    { seq: 2, time: 2, botId: 'a', name: member.name, text: '上轮答复', notice: 0 },
    { seq: 3, time: 3, botId: null, name: '', text: '本轮提问', notice: 0,
      quote: { seq: 0, name: peer.name, text: '被引原话' },
      attachments: [{ kind: 'text', name: '稿.md', path: '/fixture/稿.md', reference: '附件原文'.repeat(1000) }] },
    { seq: 4, time: 3, botId: 'b', name: peer.name, text: '同行发言', notice: 0 }
  ] }

it('recovers speech before tools only for internal groups, never for external delivery', async () => {
  const root = await mkdtemp(join(tmpdir(), 'group-receipts-'))
  try {
    await mkdir(join(root, 'runtime'))
    const model = { provider: 'fixture', id: 'one' }, settings = botSettings('cognition')
    settings.channelIndependentContext = true
    const bot = { ...member, settings, model, cwd: root, tools: [], embedding: null }
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx } } as any),
    () => ({ getModel: () => model } as any), async task => {
      if (task.botGroup) task.workerSession!.appendMessage({ role: 'assistant', api: 'openai-completions', provider: 'test',
        model: 'test', usage: emptyUsage(), timestamp: 1, stopReason: 'toolUse', content: [{ type: 'text', text: '已核对' }] })
      return { name: task.name, status: 'completed', text: task.botGroup ? '' : task.name === 'decision'
        ? '{"goal":"核对"}' : '{"dialogue":["核对"]}' }
    }, root, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
    expect(JSON.parse(await runtime.group(JSON.stringify(turn), false))).toMatchObject({ text: '已核对' })
    const channel = { ...turn, id: 'external', phase: 'direct', externalChannel: true, channelProvider: 'milky',
      messages: [{ seq: 1, time: 1, text: '核对', name: '甲', personId: 'channel:milky:1:2', botId: null, notice: 0 }] }
    expect(JSON.parse(await runtime.group(JSON.stringify(channel), false))).toMatchObject({ text: '', silence: 'empty' })
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('keeps the attributed channel transcript in perception and shares its image with thinking', async () => {
  const root = await mkdtemp(join(tmpdir(), 'channel-serial-'))
  try {
    await mkdir(join(root, 'runtime'))
    const model = { provider: 'fixture', id: 'one', input: ['text', 'image'] }, settings = botSettings('cognition')
    settings.channelIndependentContext = true
    settings.customStages.enabled = true
    settings.customStages.stages.action = { prompt: '自定行动', outputSchema: '自定格式' }
    const bot = { ...member, settings, model, cwd: root, tools: [], embedding: {} }
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
    const tasks: SubagentTask[] = []
    let query = ''
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
      if (op.action === 'recall') { query = op.query; return [{ id: 'fact', content: '已选记忆' }] }
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx } } as any),
    () => ({ getModel: () => model } as any), async task => {
      tasks.push(task)
      const text = task.name === 'understanding' ? '{"dialogue":["感知交接"],"memoryIds":["fact"]}'
        : task.name === 'decision' ? '{"goal":"思考交接","replySeq":2}' : '收到'
      return { name: task.name, status: 'completed', text }
    }, root, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
    const line = (seq: number, text: string, sender: number) => ({
      seq, time: seq, text, name: '同名', personId: 'channel:milky:1:' + sender, botId: null, notice: 0
    })
    const image = join(root, 'test.png')
    await writeFile(image, 'image')
    const request: GroupTurn = { ...turn, phase: 'direct', round: 1, externalChannel: true, channelProvider: 'milky',
      channelRoom: { provider: 'milky', appId: '1', room: '9' }, mediaFiles: [image],
      messages: [line(1, '旧消息', 1), line(2, '原始点名', 1), line(3, '触发原文', 2)],
      channelBatch: [2, 3, 4], reading: { mentions: [2], waitedSeconds: 3, mediaSeq: [4], updates: [line(4, '补充原文', 3)] } }
    const result = JSON.parse(await runtime.group(JSON.stringify(request), false))
    expect(result.error).toBeUndefined()
    expect(result.text).toBe('收到')
    expect(tasks.map(t => t.name)).toEqual(['understanding', 'decision', 'group'])
    const [observation, plan, action] = tasks.map(t => JSON.parse(t.task))
    expect(observation.recentDialogue).toMatchObject([
      { text: '旧消息', inBatch: false },
      { text: '原始点名', id: 'channel:milky:1:1', mention: true, replyTarget: false },
      { text: '触发原文', id: 'channel:milky:1:2', replyTarget: true },
      { text: '补充原文', id: 'channel:milky:1:3', inBatch: true }
    ])
    expect(tasks[0]!.botStage?.images).toHaveLength(1)
    expect(tasks[1]!.botStage?.images).toBe(tasks[0]!.botStage?.images)
    expect(plan.room.imageSources).toEqual([{ attachment: 1, seq: 4, id: 'channel:milky:1:3' }])
    expect(observation.room.imageSources).toEqual(plan.room.imageSources)
    expect(tasks[2]!.botGroup?.images).toBeUndefined()
    expect(observation.outputFormat).toContain('消息序号 seq')
    expect(plan.outputFormat).toContain('replySeq')
    expect(plan.room.instruction).not.toMatch(/\[\[PASS\]\]|直接输出回复正文|跳过工具/)
    expect(plan.room.instruction).not.toContain('endTurn')
    expect(tasks[1]!.botStage?.systemPrompt).toContain('勿代写回复或示范台词')
    expect(tasks[2]!.workerPrompt).toContain('结合语境和角色自行组织回复')
    expect(tasks[2]!.workerPrompt).toContain('仅当所有操作均已确认成功，且 toolsOnly 指定无需正文或工具已发完全部答复时，最终只输出 [[PASS]]')
    expect(tasks[2]!.workerPrompt).toContain('[[QUOTE:none]]')
    expect(plan.understanding).toContain('感知交接')
    expect(plan.memorySearchResults[0].content).toBe('已选记忆')
    expect(action.decision).toContain('思考交接')
    expect(result.replySeq).toBe(2)
    expect(action.replySeq).toBe(2)
    expect(action.targets).toEqual(plan.targets)
    expect(plan.targets).toMatchObject([{ seq: 2, trigger: false }, { seq: 3, trigger: true }, { seq: 4, trigger: false }])
    expect(tasks[2]!.workerPrompt).toContain('拉黑当前发言者只作用于 trigger=true')
    expect(tasks[2]!.workerPrompt).not.toContain('自主决定是否参与')
    expect(tasks[2]!.task).not.toMatch(/感知交接|已选记忆/)
    for (const task of tasks.slice(1)) expect(task.task).not.toMatch(/recentDialogue|旧消息|原始点名|触发原文|补充原文/)
    expect(query).toMatch(/原始点名[\s\S]*触发原文[\s\S]*补充原文/)
    expect(result.channelMemory.input.peers).toEqual(['channel:milky:1:1', 'channel:milky:1:2', 'channel:milky:1:3'])
    expect(result.channelMemory.input.text).toContain(query)
  } finally { await rm(root, { recursive: true, force: true }) }
})

it.each(['direct', 'cognition'] as const)('routes group originals to the first stage and keeps the memory original (%s)', async mode => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-prompt-'))
  try {
    await mkdir(join(root, 'runtime'))
    const model = { provider: 'fixture', id: 'one' }, settings = botSettings(mode)
    settings.memoryProfile.model = model
    settings.customStages.enabled = true
    settings.customStages.stages.action = { prompt: '自定行动', outputSchema: '自定格式' }
    const bot = { ...member, settings, model, cwd: root, tools: [], embedding: {}, projects: ['/fixture/project'],
      instructions: '个人指令', rule: '个人规则', soul: '个性说明' }
    const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
    const tasks: SubagentTask[] = []
    let remembered: BotTurnEntry[] = [], recalled = ''
    const runtime = await createBotRuntime(async op => {
      if (op.action === 'profile') return bot
      if (op.action === 'cognition') return { social: [], strategy: [], character: [] }
      if (op.action === 'recall') { recalled = op.query; return [] }
      if (op.action === 'retain') { remembered = op.entries; return { meter: [] } }
    }, join(root, 'sessions', 'bot.jsonl'), () => ({ getActiveToolNames: () => [], extensionRunner: { createCommandContext: () => ctx } } as any),
    () => ({ getModel: () => model } as any), async task => {
      if (task.name === 'memory') remembered = JSON.parse(task.task).turn
      else tasks.push(task)
      const text = task.name === 'understanding' ? '{"dialogue":["感知线索"]}' : task.name === 'decision' ? '{"goal":"核稿"}'
        : task.name === 'memory' ? '[]' : '[[CONTINUE]]\n答复'
      return { name: task.name, status: 'completed', text }
    }, root, [], () => true)
    await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
    expect(JSON.parse(await runtime.group(JSON.stringify(turn), false))).toMatchObject({ text: '答复', warning: '', continueDiscussion: true })
    const { user, recent, room } = await groupContext(turn)
    expect(room.instruction).toContain('[[CONTINUE]]')
    expect(recalled).toBe(user.text)
    expect(remembered).toEqual([])
    expect(await runtime.compact()).toContain('记忆提炼完成')
    expect(remembered.map(m => m.text)).toEqual([`【群聊：剧组】${user.text}\n导演：同行发言`, '答复'])
    expect(tasks.map(t => t.name)).toEqual(mode === 'direct' ? ['group'] : ['understanding', 'decision', 'group'])
    for (const task of tasks) {
      const payload = JSON.parse(task.task), prompt = (task.workerPrompt ?? task.botStage!.systemPrompt) + '\n' + task.task
      if (mode === 'cognition' && task.name !== 'understanding') {
        expect(prompt).not.toMatch(/本轮提问|被引原话|附件原文|recentDialogue/)
        if (task.name === 'decision') {
          expect(payload.understanding).toBe('对话：感知线索')
          expect(payload.room.instruction).toContain('第 2 轮互评')
          expect(payload.room.instruction).toContain('判断是否需要下一轮协作')
          expect(payload.room.instruction).not.toMatch(/\[\[PASS\]\]|\[\[CONTINUE\]\]/)
        } else {
          expect(task.workerPrompt).toContain('自定行动')
          expect(task.workerPrompt).toContain('[[CONTINUE]]')
          expect(task.workerPrompt).toContain('勿用 [[PASS]] 掩盖失败')
          expect(payload).toMatchObject({ decision: '目标：核稿', outputFormat: '自定格式' })
          expect(payload).not.toHaveProperty('understanding')
        }
        continue
      }
      expect(payload.user).toBe(user.text)
      expect(payload.recentDialogue).toEqual(recent.with(2, { ...recent[2]!, text: expect.stringContaining('user') })
        .map(line => ({ ...line, time: expect.stringMatching(/ 星期. \d\d:\d\d$/) })))
      for (const value of ['本轮提问', '被引原话', '附件原文'.repeat(1000), member.duty]) {
        expect(prompt.split(value)).toHaveLength(2)
      }
      if (task.name === 'understanding') continue
      for (const value of [bot.instructions, bot.rule, bot.projects[0]!]) expect(prompt.split(value)).toHaveLength(2)
      if (task.name !== 'group') continue
      expect(task.workerPrompt).toContain(room.instruction)
      expect(payload.room.roster).toMatchObject([{ id: 'self', name: member.name }, { id: 'bot:b', name: peer.name, host: true }])
    }
  } finally { await rm(root, { recursive: true, force: true }) }
})
