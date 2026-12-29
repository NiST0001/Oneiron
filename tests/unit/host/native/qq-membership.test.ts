import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import type { ChannelEvents, TextAdapter } from '../../../../src/main/bots/channels/adapter'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { Login } from '../../../../src/main/bots/channels/login'
import { ChannelScheduler } from '../../../../src/main/bots/channels/scheduler'

const request = { operation: 'send', kind: 'group', appId: '1', id: 'G', text: 'test' } as const
const permitted = { joined: true, proactive: true }

async function fixture(adapter: Pick<TextAdapter, 'send' | 'groupState'>) {
  const root = await mkdtemp(join(tmpdir(), 'qq-membership-'))
  const journal = new ChannelJournal(root)
  let events!: ChannelEvents
  const login = new Login({ provider: 'qq', appId: '1', botId: 'a', secret: 'test', groupMode: 'read' }, {
    async run(e) { events = e; e.state('online') }, reply: vi.fn(), ...adapter
  }, { open: vi.fn() }, vi.fn(), journal, new ChannelScheduler(), () => {})
  return { login, events, journal, async close() {
    await login.stop()
    journal.close()
    await rm(root, { recursive: true, force: true })
  } }
}

it.each(['membership', 'permission', 'mute', 'block', 'tool', 'logout'])('retires an upload across %s changes', async reason => {
  const started = Promise.withResolvers<{ signal: AbortSignal; active?: () => boolean }>()
  const finish = Promise.withResolvers<void>()
  const { login, events, journal, close } = await fixture({
    groupState: async () => permitted,
    async send(_, __, signal, active) {
      started.resolve({ signal, active })
      await finish.promise
      signal.throwIfAborted()
      return 'posted'
    }
  })
  const tool = new AbortController()
  const outgoing = vi.spyOn(journal, 'outgoing')
  const task = login.outreach(request, tool.signal)
  try {
    const { signal, active } = await started.promise
    events.group!('other', { joined: false }, false)
    expect(active?.()).toBe(true)
    if (reason === 'membership') {
      events.group!('G', { joined: false }, false)
      events.group!('G', permitted, true)
    } else if (reason === 'permission') {
      events.group!('G', { joined: true, proactive: false }, false)
      events.group!('G', permitted, false)
    } else if (reason === 'mute') {
      login.configure({ groupMode: 'silent' })
      login.configure({ groupMode: 'read' })
    } else if (reason === 'block') {
      login.apply([{ kind: 'group', id: 'G' }], undefined)
      login.apply([], undefined)
    } else if (reason === 'tool') tool.abort()
    else void login.stop()
    expect(signal.aborted).toBe(true)
    expect(active?.()).toBe(false)
    finish.resolve()
    await expect(task).rejects.toThrow()
    expect(outgoing).not.toHaveBeenCalled()
  } finally { finish.resolve(); await task.catch(() => {}); await close() }
})

it('discards an old membership lookup even after a fresh join and records both new receipt identifiers', async () => {
  const old = Promise.withResolvers<typeof permitted>()
  const groupState = vi.fn(async () => permitted).mockImplementationOnce(() => old.promise)
  const send = vi.fn(async () => ({ id: 'posted', refIdx: 'ref' }))
  const { events, journal, login, close } = await fixture({ groupState, send })
  const outgoing = vi.spyOn(journal, 'outgoing')
  try {
    const stale = login.outreach(request)
    events.group!('G', { joined: false }, false)
    events.group!('G', permitted, true)
    old.resolve(permitted)
    await expect(stale).rejects.toThrow('群成员资格')
    expect(send).not.toHaveBeenCalled()
    await expect(login.outreach(request)).resolves.toEqual({ messageId: 'posted', refIdx: 'ref' })
    expect(outgoing).toHaveBeenCalledWith(expect.any(String), { kind: 'group', id: 'G' }, 'posted', 'test', 'ref')
  } finally { old.resolve(permitted); await close() }
})

it('ignores delayed permissions after departure and recovers the first messages after an offline rejoin', async () => {
  const result = Promise.withResolvers<typeof permitted>()
  const groupState = vi.fn(() => result.promise)
  const { events, journal, login, close } = await fixture({ groupState })
  const receive = vi.spyOn(journal, 'receive')
  const message = { kind: 'group' as const, sender: 'u', conversation: 'G', text: 'hello', optionalReply: true }
  try {
    events.group!('G', { joined: false }, false)
    events.group!('G', permitted, false)
    events.group!('G', { joined: true, scope: 'all' }, false)
    events.receive({ ...message, id: 'old' })
    expect(login.groups?.rooms.get('G')).toEqual({ joined: false })
    expect(groupState).not.toHaveBeenCalled()
    events.state('reconnecting')
    events.state('online')
    events.receive({ ...message, id: 'first' })
    events.receive({ ...message, id: 'second' })
    expect(groupState).toHaveBeenCalledOnce()
    result.resolve(permitted)
    await vi.waitFor(() => expect(receive.mock.calls.map(([, m]) => m.id)).toEqual(['first', 'second']))
    expect(login.groups?.rooms.get('G')).toMatchObject(permitted)
  } finally { result.resolve(permitted); await close() }
})
