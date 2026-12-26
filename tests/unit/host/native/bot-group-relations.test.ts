import { expect, it, vi } from 'vitest'
import { CognitionStore } from '../../../../src/main/bots/cognition/store'
import type { BotCollection } from '../../../../src/main/bots/collection'
import type { PostgresRuntime } from '../../../../src/main/postgres/runtime'
import type { Group } from '../../../../src/main/bots/groups'
import { groupRelations } from '../../../../src/main/bots/groups/relations'
import { botSettings, toolMind } from '../../../../src/shared/bots'

const group: Group = { id: 'g', name: '群', mode: 'free', host: 'a', announcement: '',
  members: ['a', 'b', 'c', 'missing', 'offline', 'unconfigured'].map((botId, i) => ({ botId, name: `编辑#${i + 1}`, duty: '' })) }

it('projects only current peers and directed links, preserving each observer and group handle', async () => {
  const profiles = ['bot:c', 'user', 'p1', 'bot:former', 'bot:a', 'bot:b', 'self']
  const links = [['self', 'bot:b'], ['bot:b', 'self'], ['bot:b', 'bot:c'], ['bot:b', 'user'],
    ['self', 'bot:a'], ['self', 'bot:former'], ['p1', 'bot:c']].map(([from, to]) => ({
    from, to, label: '合作', status: 'reported', familiarity: '熟悉', trust: '可靠', feeling: '期待', event: '私有经历' }))
  const selects = new Map<string, unknown[]>()
  function memories({ botId }: { botId: string }) {
    const calls: unknown[] = []
    selects.set(botId, calls)
    const db = { async query(sql: string, args: unknown[]) {
      if (!sql.trimStart().startsWith('SELECT')) return
      calls.push(args)
      if (botId === 'offline') throw new Error('offline')
      // Include out-of-scope rows to check the group projection independently of SQL filtering.
      return { rows: profiles.map(id => ({ id, impression: id === 'self' ? null : `${botId}→${id}`,
        identity: '私有身份', links: links.filter(link => link.from === id) })) }
    } }
    const pg = { use: (_name: string, read: (client: typeof db) => unknown) => read(db) }
    return { cognition: new CognitionStore(pg as unknown as PostgresRuntime) }
  }
  const bots = {
    async get(botId: string) {
      if (botId === 'missing') throw new Error('missing')
      const settings = botSettings(botId === 'b' ? 'direct' : 'cognition')
      if (botId !== 'unconfigured') settings.mind = { ...toolMind, people: true, network: botId !== 'c' }
      return { botId, read: async () => ({ botId, settings }) }
    },
    memories
  } as unknown as BotCollection
  const result = await groupRelations(bots, group)
  const edge = { label: '合作', status: 'reported', familiarity: '熟悉', trust: '可靠', feeling: '期待' }
  expect(result).toEqual([
    { botId: 'a', name: '编辑#1', people: {
      people: [{ id: 'self', name: '编辑#1', impression: '' }, { id: 'bot:b', name: '编辑#2', impression: 'a→bot:b' },
        { id: 'bot:c', name: '编辑#3', impression: 'a→bot:c' }],
      links: [{ from: 'self', to: 'bot:b', ...edge }, { from: 'bot:b', to: 'self', ...edge }, { from: 'bot:b', to: 'bot:c', ...edge }]
    } },
    { botId: 'c', name: '编辑#3', people: {
      people: [{ id: 'self', name: '编辑#3', impression: '' }, { id: 'bot:a', name: '编辑#1', impression: 'c→bot:a' },
        { id: 'bot:b', name: '编辑#2', impression: 'c→bot:b' }], links: []
    } }
  ])
  expect(Object.fromEntries(selects)).toEqual({
    a: [[['self', 'bot:b', 'bot:c', 'bot:missing', 'bot:offline', 'bot:unconfigured'], true]],
    c: [[['self', 'bot:a', 'bot:b', 'bot:missing', 'bot:offline', 'bot:unconfigured'], false]],
    offline: [[['self', 'bot:a', 'bot:b', 'bot:c', 'bot:missing', 'bot:unconfigured'], true]]
  })
})

it('leaves an empty group cold', async () => {
  const get = vi.fn()
  expect(await groupRelations({ get } as unknown as BotCollection, { ...group, members: [] })).toEqual([])
  expect(get).not.toHaveBeenCalled()
})
