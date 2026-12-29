import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { PassThrough } from 'node:stream'
import { expect, it, vi } from 'vitest'
import { AGENT_FRAME_BYTES, serveAgentPipe } from '../../../../src/host/agent-pipe'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { createNativeBusinessService } from '../../../../src/host/native/business/registry'
import type { BotCollection } from '../../../../src/main/bots/collection'
import type { GroupEvent } from '../../../../src/shared/desktop-protocol/bot-groups'
import type { BotGroups, GroupRunner } from '../../../../src/main/bots/groups'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { botSettings, toolMind } from '../../../../src/shared/bots'
import { AGENT_HELLO } from '../../../../src/shared/desktop-protocol/agent'
import { IPC_EVENTS } from '../../../../src/shared/ipc'
import { makeStaticPng } from '../../../fixtures/static-png'
import { ProfilePipePeer } from '../../support/profile-pipe-peer'

it('routes group attachments, quotes, live updates, retry, read cursors, relations and stop through G1', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-group-service-'))
  const members = ['编辑', '作者'].map((name, i) => ({ botId: String(i), name, duty: '' }))
  const session = { cwd: join(root, 'editor'), sessionPath: join(root, 'editor', 'session.jsonl') }
  const settings = { ...botSettings('cognition'), mind: { ...toolMind, people: true, network: true } }
  const link = { from: 'self', to: 'bot:1', label: '合著', status: 'confirmed' }
  const bots = {
    root: join(root, 'bots'),
    list: async () => members.map(m => ({ ...m, status: 'active' })),
    open: async (botId: string) => ({ botId, status: 'active', ...session, settings }),
    get: async (id: string) => ({ read: async () => ({ settings: id === '0' ? settings : botSettings('direct') }) }),
    memories: () => ({ cognition: { relations: async () => [
      { id: 'self', impression: null, links: [{ ...link, event: '私有记录' }] },
      { id: 'bot:1', impression: '认真', links: null }
    ] } })
  } as unknown as BotCollection
  let release!: () => void
  const reply = vi.fn<GroupRunner>()
  reply.mockImplementation(async (_, turn, _signal, progress) => {
    progress!({ stage: 'action', tool: 'read', thinking: '核对', text: '已' })
    progress!({ thinking: '资料', text: '读' })
    await new Promise<void>(resolve => { release = resolve })
    if (reply.mock.calls.length === 1) throw new Error('模拟失败')
    return { text: `已读：${turn.member.name}`, usage: { tokens: 42, cost: 0.125 } }
  })
  const input = new PassThrough(), output = new PassThrough()
  const peer = new ProfilePipePeer(output, input, AGENT_FRAME_BYTES)
  const server = serveAgentPipe(input, output, { userData: root, sdkAgentDir: join(root, 'pi'), readOnly: false,
    nodeExecutable: process.execPath, runtimeEntry: join(root, 'unused') }, async (_, publish) => {
    const domain = createBotsDomain(bots, { filterModels: async models => models }, async () => [], async () => [],
      async () => [], undefined, undefined, undefined, reply, event => publish(IPC_EVENTS.BotGroup, event))
    const business = createNativeBusinessService({ domains: [domain], ownerId: 1, assertCurrent() {},
      assertTarget() { throw new Error('expected a global bots request') } })
    return { retire: business.retire, shutdown: business.shutdown, notifyNativeDocumentClosed() {},
      async request(request) {
        if (request.method !== 'business.request') throw new Error(request.method)
        return business.requestParsed(request.params)
      } }
  })
  let ticket = 0
  async function request<T = unknown>(operation: string, args: unknown) {
    const id = ++ticket, envelope = { domain: 'bots', target: null, operation, intentRevision: id }
    await peer.send({ kind: 'request', id, method: 'business.request', params: { ...envelope, args } })
    const frame = await peer.next()
    expect(frame).toMatchObject({ kind: 'response', id, ok: true, value: envelope })
    return (frame.value as { payload: T }).payload
  }
  type Page = ReturnType<BotGroups['read']>
  let sequence = 0
  async function update() {
    const event = await peer.next()
    expect(event).toMatchObject({ kind: 'event', sequence: ++sequence, channel: 'oneiron:bot-group' })
    expect(event.value).not.toHaveProperty('messages')
    return event.value as GroupEvent
  }
  try {
    await peer.text(AGENT_HELLO)
    await peer.next(); await peer.next()
    await peer.send({ kind: 'desktop-accept', major: 1, minor: 0, families: ['agent', 'control'] })
    expect((await peer.next()).kind).toBe('ready')
    const saved = await request<Page>('group.save', { group: { name: '编辑部', mode: 'mention', host: '0', announcement: '', members } })
    const groupId = saved.group.id
    expect(saved.yolo).toBe(false)
    expect(await request('group.yolo', { groupId, enabled: true, confirmed: true })).toMatchObject({ yolo: true })
    const note = await request<Page>('group.send', { groupId, after: 0, text: '原稿', paths: [] })
    const quote = note.messages[0]!.seq
    const image = join(root, '封面.png'), file = join(root, '资料.md'), png = makeStaticPng()
    await writeFile(image, png); await writeFile(file, '发送时的资料')
    const sent = await request<Page>('group.send', { groupId, after: quote, text: '@编辑 审稿', quote, paths: [image, file] })
    expect(sent).toMatchObject({ after: quote, messages: [{ text: '@编辑 审稿', quote: { seq: quote, name: '', text: '原稿' },
      attachments: [{ kind: 'image', name: '封面.png' }, { kind: 'text', name: '资料.md' }] }] })
    const userSeq = sent.messages[0]!.seq
    const live = await update()
    expect(live).toMatchObject({ id: groupId, runningMode: 'mention',
      speakers: [{ botId: '0', ...session, stage: 'action', tool: 'read', thinking: '核对资料', text: '已读' }],
      activity: { id: groupId, last: userSeq, running: true, speaking: ['0'], unread: 0 } })
    expect(live.revision).toBeGreaterThan(sent.revision)
    expect(sent.usage).not.toHaveProperty('rounds')
    const progress = reply.mock.calls[0]![3]!
    progress({ text: '第二' })
    progress({ text: '段', tool: '' })
    const delta = await update()
    expect(delta).toMatchObject({ base: live.revision, deltas: [{ botId: '0', text: '第二段', tool: '' }] })
    expect(delta).not.toHaveProperty('speakers')
    expect(await request('group.read', { groupId, after: userSeq, background: true })).toMatchObject({
      after: userSeq, messages: [], speakers: [{ botId: '0', text: '已读第二段' }] })
    release()
    const failed = (await update()).activity
    expect(failed).toMatchObject({ id: groupId, running: false, unread: 1 })
    expect(failed.revision).toBeGreaterThan(live.revision)
    expect(await request('group.read', { groupId, after: userSeq })).toMatchObject({ after: userSeq, messages: [
      { seq: failed.last, botId: '0', notice: 1, text: '模拟失败', retry: { phase: 'direct', userSeq } }
    ] })
    await rm(image); await writeFile(file, '已改稿')
    // The failed message and the desktop's current read cursor can differ.
    const later = await request<Page>('group.send', { groupId, after: failed.last, text: '另一个话题', paths: [] })
    const after = later.messages[0]!.seq
    expect(await request('group.retry', { groupId, seq: failed.last, after })).toMatchObject({ after, messages: [] })
    expect(await update()).toMatchObject({ id: groupId, activity: { last: after }, speakers: [{ botId: '0' }] })
    expect(reply).toHaveBeenCalledTimes(2)
    const retry = reply.mock.calls[1]![1]
    expect(retry.messages).toMatchObject([note.messages[0], sent.messages[0]])
    const context = await groupContext(retry)
    expect(context.user.text).toContain(`引用 #${quote} 用户：原稿`)
    expect(context.user.text).toContain('发送时的资料')
    expect(context.images).toEqual([{ type: 'image', mimeType: 'image/png', data: png.toString('base64') }])
    release()
    const done = (await update()).activity
    expect(done).toMatchObject({ id: groupId, running: false, unread: 2 })
    expect(await request('group.read', { groupId, after, details: true })).toMatchObject({ after, revision: done.revision,
      messages: [{ seq: done.last, text: '已读：编辑', notice: 0 }], usage: { rounds: [{ userSeq, round: 1, tokens: 42, cost: 0.125 }] } })
    expect(await request('group.read', { groupId, after: done.last, background: true, usagePage: { view: 'members', page: 0 } }))
      .toMatchObject({ messages: [], usage: { view: 'members', page: 0, pages: 1, entries: [{ botId: '0', tokens: 42 }] } })
    expect(await request('group.seen', { groupId, after: failed.last })).toMatchObject({ activity: { unread: 1 } })
    expect(await request('list', {})).toMatchObject({ activity: [{ id: groupId, last: done.last, unread: 1 }] })
    expect(await request('group.seen', { groupId, after: done.last })).toMatchObject({ activity: { unread: 0 } })
    expect(await request('list', {})).toMatchObject({ activity: [{ id: groupId, last: done.last, unread: 0 }] })
    expect(await request('group.relations', { groupId, after: done.last })).toEqual({ relations: [
      { botId: '0', name: '编辑', people: { people: [{ id: 'self', name: '编辑', impression: '' },
        { id: 'bot:1', name: '作者', impression: '认真' }], links: [link] } }
    ] })
    const active = await request<Page>('group.send', { groupId, after: done.last, text: '@编辑 暂停审稿' })
    const cursor = active.messages[0]!.seq
    expect(await update()).toMatchObject({ speakers: [{ botId: '0' }], activity: { running: true } })
    const signal = reply.mock.calls.at(-1)![2]
    expect(signal.aborted).toBe(false)
    expect(await request('group.send', { groupId, after: cursor, text: '排队笔记', queue: true })).toMatchObject({
      messages: [], queued: { count: 1, next: '排队笔记' }
    })
    expect(await request('group.stop', { groupId, after: cursor })).toMatchObject({
      after: cursor, messages: [], speakers: [], activity: { running: true }
    })
    expect(signal.aborted).toBe(true)
    // The runner still owns the turn until it returns. Its late reply must stay out of history.
    release()
    expect(await update()).toMatchObject({ activity: { running: false } })
    const queued = await request<Page>('group.read', { groupId, after: cursor })
    expect(queued.messages).toMatchObject([{ text: '排队笔记' }])
    const next = await request<Page>('group.send', { groupId, after: queued.messages[0]!.seq, text: '@作者 请继续' })
    expect(next.messages).toMatchObject([{ text: '@作者 请继续' }])
    expect(await update()).toMatchObject({ speakers: [{ botId: '1' }] })
    release()
    expect(await update()).toMatchObject({ activity: { running: false } })
    expect(await request('group.read', { groupId, after: next.messages[0]!.seq })).toMatchObject({
      messages: [{ botId: '1', text: '已读：作者' }]
    })
    const receipt = bots.groups!.memberRequest('1', { operation: 'send', groupId, text: '通知已发布' })
    const posted = await update()
    expect(receipt).toMatchObject({ seq: posted.activity.last, invited: [] })
    expect(posted.activity).toMatchObject({ running: false, unread: 2 })
    expect(await request('group.read', { groupId, after: next.messages[0]!.seq, background: true })).toMatchObject({
      messages: [{ botId: '1', text: '已读：作者' }, { botId: '1', name: '作者', text: '通知已发布' }]
    })
    await peer.send({ kind: 'shutdown' })
    expect((await peer.next()).kind).toBe('stopped')
    await server
  } finally {
    release?.()
    input.destroy(); output.destroy()
    await server.catch(() => {})
    await rm(root, { recursive: true, force: true })
  }
})
