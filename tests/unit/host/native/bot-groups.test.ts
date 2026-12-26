import { mkdir, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { dbTest } from './cognition-db'
import { observe, peoplePage } from '../../../../src/main/bots/cognition/social-store'
import { BotGroups, mentions, type Group, type GroupRunner, type GroupTurn } from '../../../../src/main/bots/groups'
import { createBotRuntime } from '../../../../src/main/bots/runtime'
import { botSettings, toolMind, type Bot, type BotOperation } from '../../../../src/shared/bots'

const members = ['小白', '小白兔', 'Editor'].map((name,i) => ({ name, botId: String(i), duty: ['主持', '研究', '审稿'][i]! }))
const room: Group = { id: '', name: '剧组', announcement: '第一幕', mode: 'host', host: '0', members }
const directory = members.map(m => ({ ...m, status: 'active' as const }))
const roots: string[] = []
const stores: BotGroups[] = []
async function setup(reply: GroupRunner, existing?: string) {
  const root = existing ?? await mkdtemp(join(tmpdir(), 'oneiron-group-'))
  if (!existing) roots.push(root)
  const store = new BotGroups(root, async id => ({ botId: id, status: 'active', settings: botSettings('direct') } as Bot), reply)
  stores.push(store)
  return { store, root }
}
afterEach(async () => {
  await Promise.all(stores.splice(0).map(store => store.shutdown()))
  await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true })))
})
const idle = (store: BotGroups, id: string) => vi.waitFor(() => expect(store.read(id).speaker).toBeUndefined(), { interval: 2 })

it('keeps per-room roles and paged history across reopen, with a separate stable handle for namesakes', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '收到' }))
  const { store, root } = await setup(reply)
  const first = store.save({ ...room, mode: 'mention' }, directory)
  const second = store.save({ ...room, name: '审阅', members: members.map(m => ({ ...m, duty: '审阅' })) }, directory)
  for (let i = 0; i < 83; i++) store.send(first.id, `笔记${i}`)
  expect(reply).not.toHaveBeenCalled()
  expect(store.read(second.id).messages).toHaveLength(0)
  const last = store.read(first.id)
  expect(last.earlier).toBe(true)
  expect(store.read(first.id, 0, Number(last.messages[0]?.seq)).messages).toHaveLength(3)
  await stores.pop()!.shutdown()
  const { store: reopened } = await setup(reply, root)
  expect(reopened.list()).toEqual([second, first])
  reopened.send(first.id, '@小白兔 @小白兔 请核对')
  await idle(reopened, first.id)
  expect(reply).toHaveBeenCalledTimes(1)
  expect(reply.mock.calls[0]?.[1].member.duty).toBe('研究')
  expect(reply.mock.calls[0]?.[1].messages).toHaveLength(32)
  reopened.send(second.id, '@小白兔 请审阅')
  await idle(reopened, second.id)
  expect(reply.mock.calls[1]?.[1].member.duty).toBe('审阅')
  expect(reply.mock.calls[1]?.[1].messages).toHaveLength(1)
  const twin = reopened.save(room, directory.map(m => ({ ...m, name: '同名' })))
  expect(mentions('@同名#2，@同名#3', twin.members).map(m => m.botId)).toEqual(['1','2'])
  reopened.remove(first.id)
  expect(reopened.list()).toEqual([twin, second])
})

it('freezes the in-flight host round while switches affect the next message in the same room', async () => {
  const turns: GroupTurn[] = []
  const { store } = await setup(async (_, turn) => {
    turns.push(turn)
    return { text: turn.phase === 'assign' ? '@小白兔 找资料，@Editor 复核' : turn.member.name }
  })
  const { id } = store.save(room, directory)
  store.send(id, '开始')
  store.mode(id, 'mention')
  expect(store.read(id)).toMatchObject({ runningMode: 'host', group: { mode: 'mention' } })
  await idle(store,id)
  expect(turns.map(t => t.phase)).toEqual(['assign','work','work','summary'])
  expect(turns.at(-1)?.messages.map(m => m.text)).toEqual(['开始','@小白兔 找资料，@Editor 复核','小白兔','Editor'])
  store.send(id, '笔记')
  expect(turns).toHaveLength(4)
  store.mode(id, 'free')
  store.send(id, '@Editor 先说 @小白 之后补充')
  await idle(store,id)
  expect(turns.slice(4).map(t => t.member.botId)).toEqual(['2','0'])
  expect(mentions('name@Editor.net @Editors', members)).toEqual([])
  expect(mentions('@everyone', members)).toEqual(members)
})

it('lets a member pass or hand off, skips failed replies in context, and stops the active turn', async () => {
  const called: string[] = []
  const { store } = await setup(async (_, turn, signal) => {
    called.push(turn.member.botId)
    if (turn.phase === 'direct') return new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason)))
    if (turn.member.botId === '2') throw new Error('模型离线')
    if (turn.member.botId === '1') expect(turn.messages.map(m => m.text)).toEqual(['聊聊', '@Editor 怎么看？'])
    return { text: turn.member.botId === '0' ? '@Editor 怎么看？' : '' }
  })
  const { id } = store.save({ ...room, mode: 'free' }, directory)
  store.send(id, '聊聊')
  await idle(store,id)
  expect(called).toEqual(['0','2','1'])
  expect(store.read(id).messages).toMatchObject([{ text:'聊聊' },{ botId:'0' },{ botId:'2',notice:1,text:'模型离线' }])
  store.send(id, '@everyone 继续')
  await vi.waitFor(() => expect(called).toHaveLength(4), { interval: 2 })
  store.stop(id)
  await idle(store,id)
  expect(called).toHaveLength(4)
})

dbTest('tracks peer relationships by bot identity across rooms even for namesakes', async db => {
  const owner = { name: '甲' }, mind = { ...toolMind, people: true, network: true }
  for (const [turn, id, impression] of [['群1', 'bot:a', '仔细'], ['群2', 'bot:b', '果断'], ['群3', 'bot:a', '严谨']] as const) {
    await observe(db, owner, mind, { action: 'people', source: { turn, peers: [id] },
      update: { people: [{ id, name: '同名', impression, met: true }],
        links: [{ from: 'self', to: id, label: '搭档', status: 'confirmed', feeling: impression }] } })
  }
  const a = await peoplePage(db, owner, 'bot:a')
  expect(a.people.find(p => p.id === 'bot:a')).toMatchObject({ impression: '严谨' })
  expect(a.links).toMatchObject([{ to: 'bot:a', feeling: '严谨' }])
  expect((await peoplePage(db, owner, 'bot:b')).links).toMatchObject([{ to: 'bot:b', feeling: '果断' }])
})

it('runs a cognitive group member on its own model, with social evidence and no private branch replay', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-group-runtime-'))
  roots.push(root)
  await mkdir(join(root,'runtime'))
  const model = { provider: 'fixture', id: 'one' }, calls: BotOperation[] = []
  const settings = botSettings('cognition')
  settings.mind = { ...toolMind, people: true, network: true, personality: true }
  settings.persona = '冷静'
  const bot = { ...directory[0], settings, model, cwd: root, instructions:'记录事实', tools: [], embedding: {} }
  const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [] } }
  const stages: string[] = []
  const runtime = await createBotRuntime(async op => {
    calls.push(op)
    if (op.action === 'profile') return bot
    if (op.action === 'cognition') return { social:[], strategy:[], character:[] }
    if (op.action === 'recall') return [{ id:'memory', content:'红色', revision:1 }]
  }, join(root,'sessions','private.jsonl'), () => ({ getActiveToolNames: () => [], extensionRunner:{ createCommandContext: () => ctx } } as any),
  () => ({ getModel: () => model } as any), async task => {
    stages.push(task.name)
    const text = task.name === 'understanding' ? '{"memoryIds":["memory"]}' : task.name === 'decision'
      ? '{"goal":"讨论","contacts":{"people":[{"id":"bot:1","name":"小白兔","impression":"细心"}]}}'
      : task.name === 'memory' ? '[]' : '好'
    if (task.name === 'group') {
      expect(task.model).toEqual(model)
      expect(task.workerPrompt).toContain('本群职责：主持')
      expect(task.workerSession?.getSessionFile()).toBeUndefined()
      expect(JSON.parse(task.task)).toMatchObject({ persona:'冷静', memorySearchResults:[{content:'红色'}], room:{ announcement:'第一幕' } })
    }
    return { name:task.name, status:'completed', text }
  },root,[],() => true)
  await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
  const turn: GroupTurn = { id:'turn', group:{...room,id:'room'}, member:members[0]!, phase:'direct',
    messages:[{ seq:1,botId:null,name:'',text:'你好',time:1,notice:0 }] }
  expect(JSON.parse(await runtime.group(JSON.stringify(turn), false))).toMatchObject({ text:'好' })
  expect(stages).toEqual(['understanding','decision','group','memory'])
  expect(calls.find(op => op.action === 'people')).toMatchObject({ source:{turn:'group:room:1:turn',peers:['bot:1','bot:2']} })
})
