import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { DatabaseSync } from 'node:sqlite'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { dbTest } from './cognition-db'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { createNativeBusinessService } from '../../../../src/host/native/business/registry'
import { BotCollection } from '../../../../src/main/bots/collection'
import { observe, peoplePage } from '../../../../src/main/bots/cognition/social-store'
import { BotGroups, mentions, type Group, type GroupRunner, type GroupTurn } from '../../../../src/main/bots/groups'
import { encodeNativePreviewPng } from '../../../../src/host/native/media/attachment-preview-codec'
import { groupTool } from '../../../../src/main/bots/groups/tool'
import { groupContext } from '../../../../src/main/bots/groups/context'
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
  const store = new BotGroups(root, async id => ({ botId: id, status: 'active', settings: botSettings('direct'),
    cwd: join(root, id), sessionPath: join(root, id, 'session.jsonl') } as Bot), reply)
  stores.push(store)
  return { store, root }
}
afterEach(async () => {
  await Promise.all(stores.splice(0).map(store => store.shutdown()))
  await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true })))
})
const idle = (store: BotGroups, id: string) => vi.waitFor(() => expect(store.read(id).runningMode).toBeUndefined(), { interval: 2 })

it('drains Tab messages per room after the entire discussion, preserving quotes and image copies', async () => {
  const gate = Promise.withResolvers<void>()
  const calls: string[] = []
  const { store, root } = await setup(async (_, turn) => {
    const prompt = turn.messages.at(-1)!.text
    calls.push(prompt)
    if (prompt === '@小白 等待') await gate.promise
    return { text: '完成' }
  })
  const group = { ...room, mode: 'mention' as const }
  const id = store.save(group, directory).id
  const other = store.save({ ...group, name: '另一群' }, directory).id
  const queue = (text: string, paths?: string[], quote?: number) => store.send(id, text, paths, quote, undefined, true)
  const png = await encodeNativePreviewPng({ width: 1, height: 1, rgba: Uint8Array.of(4, 5, 6, 255) })
  try {
    await queue('@小白 等待')
    const first = store.read(id).messages[0]!.seq
    const path = join(root, '截图.png')
    await writeFile(path, png)
    await queue('', [path], first)
    await rm(path)
    await queue('@小白 第二条')
    await queue('@小白 第三条')
    expect(store.read(id)).toMatchObject({ queued: { count: 3, next: '截图.png' }, messages: [{ seq: first }] })
    expect(() => store.send(id, '插队')).toThrow('发言')
    store.send(other, '独立', [], undefined, undefined, true)
    expect(store.read(other).messages[0]?.text).toBe('独立')
  } finally { gate.resolve() }
  await idle(store, id)
  const page = store.read(id)
  expect(page.queued).toBeUndefined()
  expect(calls).toEqual(['@小白 等待', '@小白 第二条', '@小白 第三条'])
  expect(page.messages.map(m => m.text)).toEqual(['@小白 等待', '完成', '', '@小白 第二条', '完成', '@小白 第三条', '完成'])
  expect(page.messages[2]?.quote?.text).toBe('@小白 等待')
  expect(await readFile(page.messages[2]!.attachments![0]!.path)).toEqual(Buffer.from(png))
})

it('posts image-only snapshots and hands off current-turn images without recursively dispatching', async () => {
  const calls: string[] = [], received: string[][] = []
  let active: GroupTurn | undefined
  const { store, root } = await setup(async (_, turn) => {
    calls.push(turn.member.botId)
    received.push((await groupContext(turn)).images.map(image => image.data))
    if (turn.member.botId === '0') {
      active = turn
      await run({ operation: 'send', groupId: 'current', images: ['图.png'], text: '@Editor 图注' })
      return { text: '@小白兔 核对' }
    }
    return { text: '收到' }
  })
  const bots = new BotCollection(root, root)
  bots.groups = store
  const sessionPath = join(root, 'a.jsonl')
  vi.spyOn(bots, 'get').mockResolvedValue({ identity: { botId: '0' }, paths: { sessions: root, files: root },
    open: async () => ({ sessionPath, cwd: root }) } as any)
  await bots.open('0')
  const tool = groupTool(bots.channel(sessionPath)!, () => active)
  const run = (args: Parameters<typeof tool.execute>[1]) => tool.execute('call', args, undefined, undefined, {} as any)
  const groupId = store.save({ ...room, mode: 'free', parallel: 3 }, directory).id
  const png = await encodeNativePreviewPng({ width: 1, height: 1, rgba: Uint8Array.of(1, 2, 3, 255) })
  const path = join(root, '图.png')
  await writeFile(path, png)
  await run({ operation: 'send', groupId, images: ['图.png', path] })
  const first = store.read(groupId).messages[0]!
  expect(first).toMatchObject({ text: '', botId: '0', memberPost: true, attachments: [{ kind: 'image' }, { kind: 'image' }] })
  expect(calls).toEqual([])
  await run({ operation: 'send', groupId, text: '@小白兔', quote: first.seq, images: [path] })
  await idle(store, groupId)
  expect(calls).toEqual(['1'])
  expect(received).toEqual([[Buffer.from(png).toString('base64')]])
  const abort = new AbortController()
  const pending = store.memberRequest('0', { operation: 'send', groupId, images: [path] }, undefined, abort.signal)
  abort.abort()
  await expect(pending).rejects.toMatchObject({ name: 'AbortError' })
  await expect(run({ operation: 'send', groupId, images: ['图.png', 'missing.png'] })).rejects.toThrow()
  await expect(run({ operation: 'send', groupId, images: ['notes.txt'] })).rejects.toThrow('图片')
  expect(store.read(groupId).messages).toHaveLength(3)
  store.send(groupId, '@小白 发图')
  await idle(store, groupId)
  expect(calls).toEqual(['1', '0', '1', '2'])
  expect(received[1]).toEqual([])
  expect(received[2]).toEqual(received[0])
  const posted = store.read(groupId).messages.find(m => m.text === '@Editor 图注')!
  expect(posted.memberPost).toBeFalsy()
  await rm(path)
  expect(await readFile(posted.attachments![0]!.path)).toEqual(Buffer.from(png))
  await expect(run({ operation: 'send', groupId: 'other', images: ['图.png'] })).rejects.toThrow('本群')
  await expect(run({ operation: 'send', groupId, images: [posted.attachments![0]!.path] })).rejects.toThrow('已结束')
})

it('routes tool calls as the permanent session member and reads only joined rooms without marking them seen', async () => {
  const reply = vi.fn<GroupRunner>()
  const { store, root } = await setup(reply)
  const bots = new BotCollection(root, root)
  bots.groups = store
  const sessionPath = join(root, 'a.jsonl')
  vi.spyOn(bots, 'get').mockResolvedValue({ identity: { botId: '0' }, paths: { sessions: root },
    open: async () => ({ sessionPath, cwd: root }) } as any)
  await bots.open('0')
  const tool = groupTool(bots.channel(sessionPath)!)
  expect(tool.name).toBe('oneiron_group')
  const run = async (args: Parameters<typeof tool.execute>[1]) => {
    const [result] = (await tool.execute('call', args, undefined, undefined, {} as any)).content
    if (result?.type !== 'text') throw new Error('expected text')
    return JSON.parse(result.text)
  }
  const joined = store.save({ ...room, avatarPng: [1, 2] }, directory)
  const groupId = joined.id
  const other = store.save({ ...room, members: members.slice(1) }, directory)
  const groups = await run({ operation: 'list' })
  expect(groups).toMatchObject([{ groupId, self: members[0], members }])
  expect(groups[0]).not.toHaveProperty('avatar')
  await expect(run({ operation: 'read', groupId: other.id })).rejects.toThrow('不在')
  const receipt = await run({ operation: 'send', groupId, text: '第一幕开拍' })
  expect(receipt).toMatchObject({ sender: '小白', invited: [] })
  expect(reply).not.toHaveBeenCalled()
  const page = await run({ operation: 'read', groupId })
  expect(page.messages).toMatchObject([{ botId: '0', seq: receipt.seq, text: '第一幕开拍' }])
  expect(store.activity(groupId).unread).toBe(1)
  store.save({ ...joined, members: members.slice(1) }, directory)
  await expect(run({ operation: 'send', groupId, text: '已退群' })).rejects.toThrow('不在')
  expect(store.read(groupId).messages).toHaveLength(1)
})

it('stores individual replies under the same member and lets a quote select just one', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '第一条\n[[NEXT:0]]\n第二条', usage: { tokens: 9 } }))
  const { store } = await setup(reply)
  const { id: groupId } = store.save(room, directory)
  store.memberRequest('0', { operation: 'send', groupId, text: '@小白兔 核对' })
  await idle(store, groupId)
  const { messages, usage } = store.read(groupId)
  expect(messages.slice(1)).toMatchObject([{ botId: '1', text: '第一条' }, { botId: '1', text: '第二条' }])
  expect(reply).toHaveBeenCalledTimes(1)
  expect(usage).toMatchObject({ rounds: [{ tokens: 9 }] })
  store.memberRequest('0', { operation: 'send', groupId, text: '确认', quote: messages[2]!.seq })
  expect(store.read(groupId).messages.at(-1)?.quote).toMatchObject({ text: '第二条' })
})

it('uses a member post as the actual turn start, skips self and supports quotes and incremental reads', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '收到', usage: { tokens: 10, cost: 0.01 } }))
  const { store } = await setup(reply)
  const { id: groupId } = store.save(room, directory)
  const send = (text: string, quote?: number) => store.memberRequest('0', { operation: 'send', groupId, text, quote })
  expect(send('@全体 核对进度')).toMatchObject({ invited: ['小白兔', 'Editor'] })
  expect(send('插话')).toHaveProperty('error')
  await idle(store, groupId)
  expect(reply).toHaveBeenCalledTimes(2)
  const context = await groupContext(reply.mock.calls[0]![1])
  expect(context.system).toContain('群成员点名')
  expect(context.user.text).toContain('【群成员 小白】')
  expect(context.recent[0]!.id).toBe('bot:0')
  const [first, second, last] = store.read(groupId).messages
  expect(store.read(groupId).usage).toMatchObject({ rounds: [{ userSeq: first!.seq, tokens: 20 }] })
  expect(send('@小白兔 请补充', second!.seq)).toMatchObject({ invited: ['小白兔'] })
  await idle(store, groupId)
  expect(store.memberRequest('0', { operation: 'read', groupId, after: last!.seq })).toMatchObject({
    messages: [{ botId: '0', quote: { name: '小白兔', text: '收到' } }, { botId: '1' }] })
  expect(store.memberRequest('0', { operation: 'read', groupId, before: second!.seq })).toMatchObject({
    messages: [{ seq: first!.seq }] })
  expect(send('@不存在 你好')).toMatchObject({ invited: [], notice: expect.any(String) })
  expect(reply).toHaveBeenCalledTimes(3)
})

it('keeps an invitation in charge while an attachment is still being copied', async () => {
  const { store, root } = await setup(async (_, __, signal) => {
    if (!signal.aborted) await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve()))
    return { text: '' }
  })
  const { id: groupId } = store.save(room, directory)
  const file = join(root, 'note.md')
  await writeFile(file, '附件')
  const copying = store.send(groupId, '@Editor', [file])
  store.memberRequest('0', { operation: 'send', groupId, text: '@小白兔 先确认' })
  await expect(copying).rejects.toThrow('还有成员在发言')
  expect(store.read(groupId).messages).toMatchObject([{ botId: '0' }])
  store.stop(groupId)
})

it('lets named speakers open free discussion and hands off before the parallel batch', async () => {
  const turns: GroupTurn[] = []
  const { store } = await setup(async (_, turn) => {
    turns.push(turn)
    const text = ({ 资产管理: '@导演 请确认', 导演: '＠编辑 核对', 编辑: '@导演 已核对' } as Record<string, string>)[turn.member.name]
    return { text: text ?? '', continueDiscussion: true }
  })
  const roster = ['旁听', '编辑', '导演', '资产管理'].map((name, i) => ({ name, botId: String(i), duty: '', status: 'active' as const }))
  const { id } = store.save({ ...room, mode: 'free', parallel: 4, rounds: 1, members: roster }, roster)
  store.send(id, '@资产管理 开始做吧')
  await idle(store, id)
  expect(turns.map(t => [t.member.name, t.phase, t.invited, t.messages.at(-1)?.text])).toEqual([
    ['资产管理', 'discuss', true, '@资产管理 开始做吧'],
    ['导演', 'discuss', true, '@导演 请确认'],
    ['编辑', 'discuss', true, '＠编辑 核对'],
    ['旁听', 'discuss', false, '@导演 已核对']
  ])
  expect((await groupContext(turns[1]!)).system).toContain('请先回应点名内容')
  expect((await groupContext(turns[3]!)).system).toContain('[[PASS]]')
})

it('shares only joined topics with actual participation, including later peers once', async () => {
  const { store } = await setup(async (_, turn) => ({ text: turn.member.name }))
  const group = store.save({ ...room, mode: 'mention' }, directory)
  store.send(group.id, '@小白兔 单独处理')
  await idle(store, group.id)
  store.send(group.id, '@小白 @Editor 合作')
  await idle(store, group.id)
  expect(store.recentGroups('0', 32).map(t => t.messages.map(m => m.text)))
    .toEqual([['@小白 @Editor 合作', '小白', 'Editor']])
  expect(store.recentGroups('0', 32, group.id)).toEqual([])
  store.save({ ...group, members: members.slice(1) }, directory)
  expect(store.recentGroups('0', 32)).toEqual([])
})

it('keeps avatars on the directory only and resets each room YOLO on reopen', async () => {
  const { store, root } = await setup(vi.fn<GroupRunner>())
  const group = store.save({ ...room, rounds: 0, members: [], avatarPng: [1, 2, 3] }, [])
  const other = store.save({ ...room, members: [] }, [])
  store.setYolo(group.id, true)
  expect(store.read(group.id).yolo).toBe(true)
  expect(store.read(other.id).yolo).toBe(false)
  store.mode(group.id, 'host')
  store.save({ ...group, name: '改名' }, [])
  const reopened = (await setup(vi.fn<GroupRunner>(), root)).store
  expect(reopened.list()).toContainEqual({ ...group, name: '改名', rounds: 0, avatar: 'AQID' })
  expect(reopened.read(group.id).yolo).toBe(false)
  expect(reopened.room(group.id)).not.toHaveProperty('avatar')
  reopened.save({ ...group, avatarPng: null }, [])
  expect(reopened.list()).toContainEqual(group)
})

it('keeps the attachment copy if SQLite rejects deletion and removes it after a committed delete', async () => {
  const { store, root } = await setup(vi.fn<GroupRunner>())
  const { id } = store.save({ ...room, members: [] }, [])
  const copy = join(root, 'group-attachments', id, 'draft.md')
  await mkdir(join(root, 'group-attachments', id), { recursive: true })
  await writeFile(copy, '保留')
  const db = new DatabaseSync(join(root, 'groups.sqlite'))
  try {
    db.exec("CREATE TRIGGER deny_delete BEFORE DELETE ON rooms BEGIN SELECT RAISE(ABORT, 'busy'); END")
    await expect(store.remove(id)).rejects.toThrow('busy')
    expect(store.room(id).name).toBe(room.name)
    expect(await readFile(copy, 'utf8')).toBe('保留')
    db.exec('DROP TRIGGER deny_delete')
    await store.remove(id)
    expect(store.list()).toEqual([])
    await expect(readFile(copy)).rejects.toMatchObject({ code: 'ENOENT' })
  } finally { db.close() }
})

it('saves the desktop new-group form without an id and reopens it via the business service', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-group-wire-'))
  roots.push(root)
  const bots = new BotCollection(root, root)
  const reply = vi.fn<GroupRunner>()
  const service = createNativeBusinessService({
    ownerId: 1, assertCurrent() {}, assertTarget() { throw new Error('expected a global request') },
    domains: [createBotsDomain(bots, { filterModels: async models => models },
      async () => [], async () => [], async () => [], undefined, undefined, undefined, reply)]
  })
  let intentRevision = 0
  const request = (operation: string, args: unknown) => service.request(JSON.stringify({
    domain: 'bots', target: null, operation, args, intentRevision: ++intentRevision
  })).then(r => r.payload)
  try {
    const form = { name: '编辑部', announcement: '', mode: 'free', host: '', members: [] }
    const saved = await request('group.save', { group: form }) as { group: Group }
    expect(saved.group).toEqual({ ...form, id: expect.any(String) })
    expect(await request('list', {})).toMatchObject({ groups: [saved.group] })
    expect(await request('group.read', { groupId: saved.group.id })).toMatchObject({ group: saved.group, messages: [] })
    expect(reply).not.toHaveBeenCalled()
  } finally {
    await service.shutdown()
    await bots.shutdown()
  }
})

it('creates an empty room, stores notes in every mode and keeps history after removing the last member', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '收到' }))
  const { store } = await setup(reply)
  const empty = store.save({ ...room, members: [] }, [])
  expect(empty.host).toBe('')
  for (const mode of ['host', 'free', 'mention'] as const) {
    store.mode(empty.id, mode)
    store.send(empty.id, '@everyone ' + mode)
    expect(store.read(empty.id).runningMode).toBeUndefined()
  }
  expect(reply).not.toHaveBeenCalled()
  const solo = store.save({ ...empty, members: [members[1]!] }, directory)
  expect(solo.host).toBe('1')
  store.send(solo.id, '整理资料')
  await idle(store, solo.id)
  expect(reply).toHaveBeenCalledTimes(1)
  expect(reply.mock.calls[0]?.[1].messages).toHaveLength(4)
  expect(store.save({ ...solo, members: [] }, []).host).toBe('')
  expect(store.read(solo.id).messages).toHaveLength(5)
  expect(store.save({ ...empty, members }, directory).host).toBe('0')
  expect(store.save({ ...empty, members: members.slice(1) }, directory).host).toBe('1')
})

it('removes active and queued members immediately and admits newcomers on the next message', async () => {
  const calls: string[] = []
  const { store, root } = await setup(async (_, turn, signal) => {
    calls.push(turn.member.botId)
    if (calls.length === 1) {
      await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve()))
      return { text: '已移除的回复' }
    }
    return { text: turn.group.members.map(m => m.botId).join(',') }
  })
  const saved = store.save(room, directory)
  store.send(saved.id, '@everyone 讨论')
  await vi.waitFor(() => expect(calls).toEqual(['0']), { interval: 2 })
  expect(store.read(saved.id).speakers[0]).toMatchObject({ cwd: join(root, '0'), sessionPath: join(root, '0', 'session.jsonl') })
  const newcomer = { botId: 'new', name: '新成员', duty: '记录', status: 'active' as const }
  const changed = store.save({ ...saved, members: [members[2]!, newcomer] }, [...directory, newcomer])
  expect(changed.host).toBe('2')
  await idle(store, saved.id)
  expect(store.read(saved.id).speakers).toEqual([])
  expect(calls).toEqual(['0', '2'])
  expect(store.read(saved.id).messages.map(m => m.text)).toEqual(['@everyone 讨论', '2'])
  store.send(saved.id, '@everyone 继续')
  await idle(store, saved.id)
  expect(calls).toEqual(['0', '2', '2', 'new'])
})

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
  const earlier = store.read(first.id, 0, last.messages[0]!.seq)
  expect(earlier.messages).toHaveLength(3)
  const catchup = store.read(first.id, earlier.messages[0]!.seq)
  expect(catchup.more).toBe(true)
  expect(catchup.messages[0]!.text).toBe('笔记1')
  expect(store.read(first.id, catchup.messages.at(-1)!.seq).messages.map(m => m.text)).toEqual(['笔记81', '笔记82'])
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
  await reopened.remove(first.id)
  expect(reopened.list()).toEqual([twin, second])
})

it('keeps unmatched or removed handles out of automatic discussion and preserves mention order', async () => {
  const reply = vi.fn<GroupRunner>()
  const { store } = await setup(reply)
  const same = directory.map(m => ({ ...m, name: '导演' }))
  const saved = store.save(room, same)
  expect(mentions('@导演#3 @全体', saved.members).map(m => m.botId)).toEqual(['2', '0', '1'])
  const solo = store.save({ ...saved, members: saved.members.slice(0, 1) }, same)
  for (const mode of ['free', 'host', 'mention'] as const) {
    store.mode(solo.id, mode)
    for (const text of ['@导演助理 整理', '@导演#2 请复核', '@全体成员']) {
      expect(store.send(solo.id, text)).toContain('未匹配')
      expect(store.read(solo.id).runningMode).toBeUndefined()
    }
  }
  expect(store.read(solo.id).messages).toHaveLength(9)
  expect(mentions('@导演，开始', solo.members)).toEqual(solo.members)
  expect(reply).not.toHaveBeenCalled()
})

it('keeps adjacent handles, emoji and email addresses distinct in automatic modes', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '收到' }))
  const { store } = await setup(reply)
  const bots = directory.map((m,i) => ({ ...m, name: ['AI','导演','🎥'][i]! }))
  const saved = store.save({ ...room, mode: 'free' }, bots)
  expect(mentions('foo@example.org @AI@导演@🎥', saved.members)).toEqual(saved.members)
  expect(mentions('＠导演＠AI', saved.members).map(m => m.botId)).toEqual(['1','0'])
  expect(mentions('@导演@AI@全体', saved.members).map(m => m.botId)).toEqual(['1','0','2'])
  expect(mentions('foo@AI', saved.members)).toEqual([])
  const next = store.save({ ...saved, members: saved.members.slice(0,2) }, bots)
  for (const mode of ['free','host','mention'] as const) {
    store.mode(next.id, mode)
    for (const text of ['@🎥 复核','@🇨🇳 复核','@导演🎥 复核','@‼️ 复核']) expect(store.send(next.id, text)).toContain('未匹配')
  }
  expect(reply).not.toHaveBeenCalled()
  store.send(next.id, '@AI@导演 复核')
  await idle(store, next.id)
  expect(reply.mock.calls.map(([,turn]) => turn.member.name)).toEqual(['AI','导演'])
})

it('reserves removed handles across empty rosters, mode changes and reopen, restoring only the same bot', async () => {
  const reply = vi.fn<GroupRunner>()
  const { store, root } = await setup(reply)
  const bots = directory.map(m => ({ ...m, name: '小白' }))
  const first = store.save({ ...room, members: members.slice(0,2) }, bots)
  store.save({ ...first, members: [] }, bots)
  store.mode(first.id, 'free')
  await stores.pop()!.shutdown()
  const { store: reopened } = await setup(reply, root)
  const next = reopened.save({ ...first, members: [members[2]!] }, bots)
  expect(next.members[0]?.name).toBe('小白#3')
  expect(reopened.list()).toEqual([next])
  expect(reopened.read(first.id).group).toEqual(next)
  expect(reopened.send(first.id, '@小白#2 旧稿')).toContain('未匹配')
  expect(reply).not.toHaveBeenCalled()
  const restored = reopened.save({ ...next, members: [...next.members, members[1]!] }, bots)
  expect(restored.members.map(m => m.name)).toEqual(['小白#3','小白#2'])
  expect(reopened.save(room, bots).members[0]?.name).toBe('小白')
})

it('recovers previous authors from legacy rooms without a handle registry', async () => {
  const reply = vi.fn<GroupRunner>(async () => ({ text: '收到' }))
  const { store, root } = await setup(reply)
  const bots = directory.map(m => ({ ...m, name: '同名' }))
  const first = store.save({ ...room, members: members.slice(0,2) }, bots)
  store.send(first.id, '@同名#2 初稿')
  await idle(store, first.id)
  store.save({ ...first, members: members.slice(0,1) }, bots)
  await stores.pop()!.shutdown()
  const db = new DatabaseSync(join(root, 'groups.sqlite'))
  try { db.exec("UPDATE rooms SET config=json_remove(config,'$.handles')") } finally { db.close() }
  const { store: reopened } = await setup(reply, root)
  const saved = reopened.save({ ...first, members: [members[2]!,members[0]!] }, bots)
  expect(saved.members.map(m => m.name)).toEqual(['同名#3','同名'])
  expect(reopened.send(first.id, '@同名#2 复核')).toContain('未匹配')
  expect(reply).toHaveBeenCalledOnce()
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
  expect(turns.slice(4).map(t => [t.member.botId, t.invited])).toEqual([['2',true],['0',true],['1',false]])
  store.mode(id, 'mention')
  store.send(id, '@Editor 复核')
  await idle(store,id)
  expect(turns.slice(7).map(t => [t.member.botId, t.phase])).toEqual([['2','direct']])
  expect(mentions('name@Editor.net @Editors', members)).toEqual([])
  expect(mentions('@everyone', members)).toEqual(members)
})

it('lets a member pass or hand off, skips failed replies in context, and stops the active turn', async () => {
  const called: string[] = []
  const { store } = await setup(async (_, turn, signal) => {
    called.push(turn.member.botId)
    if (turn.messages.at(-1)?.text === '@everyone 继续') return new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason)))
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
  settings.contextTurns = 1
  settings.persona = '冷静'
  const bot = { ...directory[0], settings, model, cwd: root, instructions:'记录事实', tools: [], embedding: {} }
  const ctx = { isIdle: () => true, sessionManager: { getBranch: () => [], getSessionId: () => 'sid' } }
  let cancel = false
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
    if (task.name === 'understanding') expect(JSON.parse(task.task).room.announcement).toBe('第一幕')
    if (task.name === 'decision') expect(JSON.parse(task.task).memorySearchResults).toMatchObject([{ content: '红色' }])
    if (task.name === 'group') {
      if (cancel) await runtime.group('cancelled', true)
      else {
        const tool = runtime.tools.find(t => t.name === 'oneiron_group')!
        await tool.execute('frame', { operation: 'send', groupId: 'current', images: ['画面.png'] } as never,
          undefined, undefined, {} as any)
      }
      expect(task.model).toEqual(model)
      expect(task.workerPrompt).toContain('本群职责：主持')
      expect(task.workerSession?.getSessionFile()).toBeUndefined()
      expect(JSON.parse(task.task)).toMatchObject({ persona:'冷静', decision:'目标：讨论' })
      expect(task.task).not.toMatch(/红色|第一幕/)
    }
    return { name:task.name, status:'completed', text }
  },root,[],() => true)
  await runtime.extension({ on() {}, getActiveTools: () => [], setActiveTools() {} } as any)
  const turn: GroupTurn = { id:'turn', group:{...room,id:'room'}, member:members[0]!, phase:'direct',
    messages:[{ seq:1,botId:null,name:'',text:'你好',time:1,notice:0 }] }
  expect(JSON.parse(await runtime.group(JSON.stringify(turn), false))).toMatchObject({ text:'好' })
  expect(stages).toEqual(['understanding','decision','group','memory'])
  expect(calls.find(op => op.action === 'group')).toMatchObject({
    turnId: 'turn', request: { operation: 'send', groupId: 'room', images: ['画面.png'] }
  })
  expect(calls.find(op => op.action === 'people')).toMatchObject({ source:{turn:'group:room:1:turn',peers:['bot:1','bot:2']} })
  cancel = true
  const stopped = await runtime.group(JSON.stringify({ ...turn, id: 'cancelled' }), false)
  expect(JSON.parse(stopped)).toHaveProperty('error')
  expect(calls.filter(op => op.action === 'people')).toHaveLength(1)
  expect(stages.filter(stage => stage === 'memory')).toHaveLength(1)
})
