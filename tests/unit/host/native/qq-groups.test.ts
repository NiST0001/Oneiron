import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { BotChannels } from '../../../../src/main/bots/channels'
import { groupEvent } from '../../../../src/main/bots/channels/qq-groups'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { botSettings, type Bot } from '../../../../src/shared/bots'
import { expect, it, vi } from 'vitest'
import { QQAdapter, qqText } from '../../../../src/main/bots/channels/qq'

const account = { botId: 'a', appId: '1', provider: 'qq', secret: 'test', groupMode: 'read' as const }
const original = { group_openid: 'G1', author: { member_openid: 'u', member_nickname: '老张' }, id: '1', content: 'hello' }

it('distinguishes full stream mentions, other members and everyone without trusting raw text', () => {
  const parse = (extra: object) => qqText('GROUP_MESSAGE_CREATE', { ...original, ...extra }, account)
  expect(parse({})).toMatchObject({ nickname: '老张', optionalReply: true, text: 'hello' })
  expect(parse({ content: '<@all> <@A>', mentions: [{ member_openid: 'A', username: '张三' }] }))
    .toMatchObject({ optionalReply: true, text: '@全体成员 @张三 (A)' })
  expect(parse({ content: '<@B>', mentions: [{ member_openid: 'B', is_you: true }] })?.text).toBe('[提及机器人]')
  expect(parse({ mentions: [{ is_you: true }] })?.optionalReply).toBeFalsy()
  expect(parse({ author: { member_openid: 'B', bot: true } })).toBeUndefined()
  expect(parse({ message_scene: { ext: ['msg_idx=abc==', 'ref_msg_idx=xyz==', 'auth_token=private'] } }))
    .toMatchObject({ messageIndex: 'abc==', quoteId: 'xyz==' })
  expect(qqText('GROUP_MESSAGE_CREATE', original, { ...account, groupMode: 'mention' })).toBeUndefined()
})

it('syncs room state, keeps gateway overrides over late requests and deduplicates both event streams', async () => {
  const root = await mkdtemp(join(tmpdir(), 'official-groups-'))
  const bot = { botId: 'a', name: 'Bot', status: 'active', settings: botSettings('direct') } as Bot
  let events!: ChannelEvents
  const reply = vi.fn(), send = vi.fn(async () => 'posted')
  const pending = Promise.withResolvers<{ joined: boolean; proactive: boolean }>()
  const groupState = vi.fn(async () => ({ joined: true, proactive: true })).mockImplementationOnce(() => pending.promise)
  const service = new BotChannels(root, { list: async () => [{ botId: bot.botId, name: bot.name, status: bot.status, mode: bot.settings.mode }], open: async () => bot },
    async (_, turn) => ({ text: turn.messages.at(-1)?.quote?.text ?? 'no quote' }),
    { qq: () => ({ async run(e) { events = e; e.state('online') }, reply, send, groupState }) },
    { async store() { return 'abc' }, async read() { return 'test' }, async remove() {} })
  try {
    await service.update('a', account)
    const keys = { provider: 'qq' as const, appId: account.appId }
    await service.update('a', { ...keys, preferences: { room: 'G1', settings: { mentionSeconds: 0 } } })
    const event = (type: string, data: object = {}) => events.group!('G1', groupEvent(type, data)!, type === 'GROUP_ADD_ROBOT')
    event('GROUP_ADD_ROBOT')
    event('GROUP_BOT_RECV_SCOPE_CHANGE', { recv_msg_setting: 'all' })
    event('GROUP_BOT_PROACTIVE_MSG_CHANGE', { allow_proactive_msg: false })
    pending.resolve({ joined: true, proactive: true })
    await pending.promise
    expect((await service.update('a'))[0]?.qqGroups?.G1).toMatchObject({ joined: true, scope: 'all', proactive: false })
    events.receive(qqText('GROUP_MESSAGE_CREATE', { ...original, message_scene: { ext: ['msg_idx=m=='] } }, account)!)
    const question = { ...original, id: '2', message_scene: { ext: ['ref_msg_idx=m=='] } }
    events.receive(qqText('GROUP_MESSAGE_CREATE', question, account)!)
    expect(reply).not.toHaveBeenCalled()
    for (const type of ['GROUP_AT_MESSAGE_CREATE', 'GROUP_MESSAGE_CREATE', 'GROUP_AT_MESSAGE_CREATE']) {
      events.receive(qqText(type, { ...original, id: '2' }, account)!)
    }
    await vi.waitFor(() => expect(reply).toHaveBeenCalledOnce())
    expect(reply.mock.calls[0]?.[1]).toBe('hello')
    const post = { ...keys, operation: 'send' as const, kind: 'group' as const, id: 'G1', text: 'ok' }
    expect(await service.outreach('a', { operation: 'accounts' })).toMatchObject([keys])
    expect(await service.outreach('a', { ...keys, operation: 'groups' })).toMatchObject([{ id: 'G1', proactive: false }])
    groupState.mockResolvedValueOnce({ joined: true, proactive: false })
    await expect(service.outreach('a', post)).rejects.toThrow('主动发言')
    expect(send).not.toHaveBeenCalled()
    event('GROUP_BOT_PROACTIVE_MSG_CHANGE', { allow_proactive_msg: true })
    await expect(service.outreach('a', post)).resolves.toEqual({ messageId: 'posted' })
    expect(send).toHaveBeenCalledOnce()
    event('GROUP_DEL_ROBOT')
    await expect(service.outreach('a', post)).rejects.toThrow('退出')
    expect(await service.outreach('a', { ...keys, operation: 'groups' })).toEqual([])
    expect((await service.update('a'))[0]?.qqGroups?.G1).toEqual({ joined: false })
    events.receive(qqText('GROUP_AT_MESSAGE_CREATE', { ...question, id: '3' }, account)!)
    expect((await service.update('a'))[0]?.activity).toHaveLength(3)
    event('GROUP_ADD_ROBOT')
    await service.update('a', { ...keys, preferences: { room: 'G1', settings: { mode: 'auto', mergeSeconds: 8 } } })
    for (const type of ['GROUP_MESSAGE_CREATE', 'GROUP_AT_MESSAGE_CREATE', 'GROUP_AT_MESSAGE_CREATE']) {
      events.receive(qqText(type, { ...original, id: '4' }, account)!)
    }
    await vi.waitFor(() => expect(reply).toHaveBeenCalledTimes(2))
    expect(reply.mock.calls[1]?.[0].optionalReply).toBeFalsy()
  } finally { await service.shutdown(); await rm(root, { recursive: true, force: true }) }
})

it('uses bot_state and official media uploads without passive IDs or authorization on signed PUTs', async () => {
  const root = await mkdtemp(join(tmpdir(), 'qq-upload-'))
  const adapter = new QQAdapter(account), signal = new AbortController().signal
  const peer = { kind: 'group' as const, id: 'G1' }
  const url = 'https://upload.invalid/part'
  const posts: Record<string, unknown>[] = []
  const blocks: number[] = []
  let active = true
  vi.stubGlobal('fetch', async (path: string, options: RequestInit) => {
    if (path === url) {
      expect(options.headers).toBeUndefined()
      blocks.push((options.body as Buffer).length)
      return new Response(null)
    }
    if (path.endsWith('getAppAccessToken')) return Response.json({ access_token: 'token', expires_in: '7200' })
    if (path.endsWith('/bot_state')) return Response.json({ allow_proactive_msg: false, recv_msg_setting: 'mention_and_context' })
    const body = JSON.parse(String(options.body))
    if (path.endsWith('/files')) {
      expect(body.srv_send_msg).toBe(false)
      if (body.file_data) active = false
      return Response.json({ file_info: 'media' })
    }
    if (path.endsWith('/upload_prepare')) return Response.json({ upload_id: 'upload', block_size: '5000000',
      parts: [0, 1].map(index => ({ index, presigned_url: url })) })
    if (path.endsWith('/upload_part_finish')) return new Response(null, { status: 204 })
    posts.push(body)
    return Response.json({ id: 'ok' })
  })
  try {
    expect(await adapter.groupState(peer.id, signal)).toMatchObject({ proactive: false, scope: 'mention_and_context' })
    await adapter.send(peer, { text: 'hello' }, signal)
    const file = join(root, 'clip.mp4')
    await writeFile(file, Buffer.alloc(5000001))
    await adapter.send(peer, { file, kind: 'video' }, signal)
    expect(blocks).toEqual([5000000, 1])
    await writeFile(file, 'short')
    await expect(adapter.send(peer, { file, kind: 'video' }, signal, () => active)).rejects.toThrow('cancelled')
    expect(posts).toEqual([{ msg_type: 0, content: 'hello' }, { msg_type: 7, media: { file_info: 'media' } }])
  } finally { vi.unstubAllGlobals(); await rm(root, { recursive: true, force: true }) }
})
