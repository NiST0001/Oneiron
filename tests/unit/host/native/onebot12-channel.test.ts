import { accountId } from '../../../../src/main/bots/channels/registry'
import { channelPersonId, channelTopic } from '../../../../src/main/bots/channels/identity'
import { currentProvider } from '../../../../src/shared/desktop-protocol/bot-channels'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { BotChannels } from '../../../../src/main/bots/channels'
import type { ChannelEvents } from '../../../../src/main/bots/channels/adapter'
import { groupContext } from '../../../../src/main/bots/groups/context'
import { botSettings, type Bot } from '../../../../src/shared/bots'

it.each([['napcat', 'onebot12'], ['llbot', 'satori']] as const)('keeps %s account, topic and person identities', (old, provider) => {
  const account = { provider, botId: 'a', appId: '123' }
  const message = { kind: 'direct' as const, conversation: '42', sender: '42' }
  expect(currentProvider(old)).toBe(provider)
  expect(accountId(account)).toBe(JSON.stringify(['a', old, '123']))
  expect(channelPersonId(account, message)).toBe('channel:' + old + ':123:42')
  expect(channelTopic(account, message)).toBe(channelTopic({ ...account, provider: old }, message))
})

it('scopes OneBot 12 contacts, silent decisions, proactive history and blocks to the bound bot', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-onebot12-'))
  const bot = { botId: 'a', name: 'A', status: 'active', settings: botSettings('direct') } as Bot
  const key = { provider: 'onebot12', appId: '123' }
  let events!: ChannelEvents
  const reply = vi.fn(), send = vi.fn(async () => '17'), llSend = vi.fn(async () => '1|42|18')
  const service = new BotChannels(root, { list: async () => [{ ...bot, avatar: bot.avatar ?? undefined, mode: 'direct' as const }], open: async () => bot },
    async (_, turn) => {
      const context = await groupContext(turn)
      return { text: context.system.includes('[[PASS]]') ? '[[PASS]]' : 'hello' }
    }, { onebot11: () => ({ async run(e) { e.state('online') }, reply, async send() { return 'v11' } }),
      milky: () => ({ async run(e) { e.state('online') }, reply, async send() { return '19' } }),
      satori: () => ({ async run(e) { e.state('online') }, reply, send: llSend }),
      onebot12: () => ({ async run(e) { events = e; e.state('online') }, reply, send,
      async contacts() { return [{ id: '42', name: 'B' }] } }) })
  try {
    for (const [provider, protocol] of [['milky', 'Milky'], ['satori', 'Satori'], ['onebot11', 'WebSocket'], ['onebot12', 'WebSocket']] as const) {
      await expect(service.update('a', { provider, appId: '  ', secret: 'env' })).rejects.toThrow('使用 env')
      await expect(service.update('a', { provider, appId: '123', secret: '', endpoint: 'invalid URL' })).rejects.toThrow(protocol)
    }
    const rows = await service.update('a', { ...key, secret: '', groupMode: 'auto' })
    expect(rows[0]).toMatchObject({ ...key, endpoint: 'ws://127.0.0.1:3001', state: 'online' })
    await service.update('a', { ...key, preferences: { room: '9', settings: { mergeSeconds: 0 } } })
    events.receive({ id: '1', sender: '42', kind: 'group', conversation: '9', optionalReply: true, text: 'hi' })
    await vi.waitFor(async () => expect((await service.update('a'))[0]?.activity[0]?.state).toBe('ignored'))
    expect(reply).not.toHaveBeenCalled()
    const request = { operation: 'send', appId: '123', kind: 'user', id: '42', text: 'hello' } as const
    await expect(service.outreach('b', request)).rejects.toThrow()
    expect(await service.outreach('a', { operation: 'friends', appId: '123' })).toEqual([{ id: '42', name: 'B' }])
    expect(await service.outreach('a', request)).toEqual({ messageId: '17' })
    const history = service.recentChannels(bot)
    expect(history).toMatchObject([
      { source: expect.stringContaining('OneBot 12'), messages: [{ botId: null, text: 'hi' }] },
      { source: expect.stringContaining('OneBot 12'), messages: [{ botId: 'a', text: 'hello' }] }
    ])
    await service.update('a', { ...key, block: { kind: 'user', id: '42', enabled: true } })
    expect(await service.outreach('a', { operation: 'friends', appId: '123' })).toEqual([])
    expect(await service.outreach('a', { operation: 'groups', appId: '123' })).toEqual([{ id: '42', name: 'B' }])
    await expect(service.outreach('a', request)).rejects.toThrow('黑名单')
    expect(send).toHaveBeenCalledOnce()
    const ll = { provider: 'satori', appId: '123' } as const
    const both = await service.update('a', { ...ll, secret: '' })
    expect(both.find(a => a.provider === 'satori')).toMatchObject({ endpoint: 'http://127.0.0.1:5600', groupMode: 'mention' })
    expect(await service.outreach('a', { operation: 'accounts' })).toMatchObject([key, ll])
    expect(await service.outreach('a', { ...request, ...ll })).toEqual({ messageId: '1|42|18' })
    expect(llSend).toHaveBeenCalledOnce()
    expect(send).toHaveBeenCalledOnce()
    expect(service.recentChannels(bot).at(-1)?.source).toContain('Satori')
    const v11 = { provider: 'onebot11', appId: key.appId } as const
    const rows11 = await service.update('a', { ...v11, secret: '' })
    expect(rows11.find(a => a.provider === 'onebot11')).toMatchObject({ endpoint: 'ws://127.0.0.1:3001', state: 'online' })
    expect(await service.outreach('a', { ...request, ...v11 })).toEqual({ messageId: 'v11' })
    expect(service.recentChannels(bot).at(-1)?.source).toContain('OneBot 11')
    await expect(service.outreach('a', request)).rejects.toThrow('黑名单')
    const milky = { provider: 'milky', appId: key.appId } as const
    await expect(service.update('a', { ...milky, secret: '', endpoint: 'ws://127.0.0.1:3000' })).rejects.toThrow('Milky')
    const fetchLogin = vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
      Response.json({ status: 'ok', retcode: 0, data: { uin: 123 } }))
    const auto = { ...milky, appId: '  ', secret: '' }
    const rowsMilky = await service.update('a', auto)
    expect(fetchLogin.mock.calls[0]?.[0]).toBe('http://127.0.0.1:3000/api/get_login_info')
    await service.update('a', { ...milky, preferences: { room: '9', settings: { mode: 'silent' } } })
    const again = await service.update('a', auto)
    expect(again.filter(row => row.provider === 'milky')).toMatchObject([{ ...milky, rooms: { '9': { mode: 'silent' } } }])
    await expect(service.update('b', auto)).rejects.toThrow('已绑定其他智能体')
    fetchLogin.mockRejectedValueOnce(new Error('test-private-token'))
    await expect(service.update('a', auto)).rejects.toThrow('未识别到在线账号')
    fetchLogin.mockRestore()
    expect(rowsMilky.find(a => a.provider === 'milky')).toMatchObject({ endpoint: 'http://127.0.0.1:3000', groupMode: 'mention' })
    expect(await service.outreach('a', { ...request, ...milky })).toEqual({ messageId: '19' })
    expect(service.recentChannels(bot).at(-1)?.source).toContain('Milky')
    await service.update('a', milky)
    await service.update('a', v11)
    await service.update('a', ll)
    await service.update('a', key)
    expect(await service.outreach('a', { operation: 'accounts' })).toEqual([])
  } finally {
    vi.restoreAllMocks()
    await service.shutdown()
    await rm(root, { recursive: true, force: true })
  }
})
