import { DatabaseSync } from 'node:sqlite'
import { afterEach, expect, it, vi } from 'vitest'
import type { Group, GroupMember, GroupRunner, GroupTurn, Message } from '../../../../src/main/bots/groups'
import * as context from '../../../../src/main/bots/groups/context'
import { startDiscussion } from '../../../../src/main/bots/groups/discussion'
import { GroupUsage } from '../../../../src/main/bots/groups/usage'
import { botSettings, type Bot } from '../../../../src/shared/bots'

const members = ['甲', '乙', '丙', '丁'].map(name => ({ botId: name, name, duty: '' }))
const group: Group = { id: 'room', name: '讨论', mode: 'free', host: '甲', announcement: '', members }
const open = async (botId: string) => ({ botId, status: 'active', settings: botSettings('direct'),
  cwd: `/bots/${botId}`, sessionPath: `/bots/${botId}/session` } as Bot)
let db: DatabaseSync
afterEach(() => db.close())
function setup(settings: Partial<Group>) {
  db = new DatabaseSync(':memory:')
  db.exec("CREATE TABLE rooms(id TEXT PRIMARY KEY); INSERT INTO rooms VALUES('room')")
  const usage = new GroupUsage(db), messages: Message[] = []
  const store = {
    usage: () => usage,
    recent: (_id: string, turns: number, through = Infinity) => {
      const rows = messages.filter(m => !m.notice && m.seq <= through)
      const first = rows.filter(m => !m.botId).slice(-turns)[0]!
      return rows.slice(rows.indexOf(first))
    },
    append(_id: string, text: string, member?: GroupMember, notice = false, extra?: Partial<Message>) {
      const seq = messages.length + 1
      messages.push({ seq, botId: member?.botId ?? null, name: member?.name ?? '', time: 1, text, notice: +notice, ...extra })
      return seq
    }
  }
  store.append(group.id, '开始')
  return { store, room: { ...group, ...settings }, id: group.id, messages }
}

it('shares a snapshot within each batch, commits in roster order and feeds the next review round', async () => {
  const { store, room, id } = setup({ parallel: 2, rounds: 2 })
  const turns: GroupTurn[] = [], changed = vi.fn()
  const windows = vi.spyOn(context, 'recentMessages')
  let release!: () => void
  const wait = new Promise<void>(resolve => { release = resolve })
  const run = startDiscussion(room, [], store, open, async (bot, turn, _, progress) => {
    turns.push(turn)
    if (turn.round === 1 && bot.botId === '甲') {
      progress!({ text: '@', thinking: '分', stage: 'action' })
      progress!({ text: '丁', thinking: '析', tool: 'read' })
      await wait
      return { text: '@丁', continueDiscussion: true }
    }
    progress!({ text: bot.botId })
    return { text: bot.botId }
  }, changed)
  await vi.waitFor(() => expect(turns).toHaveLength(2), { interval: 2 })
  expect(changed).toHaveBeenCalled()
  expect(run.speakers[0]).toMatchObject({ botId: '甲', cwd: '/bots/甲', sessionPath: '/bots/甲/session',
    text: '@丁', thinking: '分析', tool: 'read', stage: 'action' })
  expect(run.speakers[1]).toMatchObject({ botId: '乙', text: '乙' })
  expect(run.speakers[1]).not.toHaveProperty('sessionPath')
  expect(store.recent(id, 1)).toHaveLength(1)
  release()
  await run.done
  expect(windows.mock.calls.map(([rows]) => rows.length)).toEqual([1, 3, 4, 5, 7])
  expect(turns.map(t => [t.round, t.member.name, t.messages.length])).toEqual([
    [1, '甲', 1], [1, '乙', 1], [1, '丁', 3], [1, '丙', 4], [2, '甲', 5], [2, '乙', 5], [2, '丙', 7], [2, '丁', 7]
  ])
  expect(turns[4]?.messages.map(m => m.text)).toEqual(['开始', '@丁', '乙', '丁', '丙'])
  expect(store.recent(id, 1).slice(1).map(m => m.round)).toEqual([1, 1, 1, 1, 2, 2, 2, 2])
  expect(run.speakers).toEqual([])
})

it.each([[0, 10], [8, 2], [1, 1]])('treats %i as a ceiling, stopping when nobody asks to continue', async (rounds, count) => {
  const { store, room } = setup({ members: members.slice(0, 1), rounds })
  const reply = vi.fn<GroupRunner>(async (_, turn) => ({ text: '核对', continueDiscussion: turn.round! < (rounds ? 2 : 10) }))
  await startDiscussion(room, [], store, open, reply).done
  expect(reply).toHaveBeenCalledTimes(count)
})

it('prepares the largest active window once after slow opens and applies per-member turn and token limits', async () => {
  const { store, room, id } = setup({ parallel: 4 })
  store.append(id, '旧回复', members[0])
  store.append(id, '资料'.repeat(100))
  const userSeq = store.append(id, '当前问题')
  const read = vi.spyOn(store, 'recent'), prepare = vi.spyOn(context, 'prepareMessages')
  const windows = vi.spyOn(context, 'recentMessages')
  let release!: () => void
  const wait = new Promise<void>(resolve => { release = resolve })
  const reply = vi.fn<GroupRunner>(async () => ({ text: '', usage: { tokens: 1 } }))
  const run = startDiscussion(room, [], store, async botId => {
    const bot = await open(botId)
    if (botId === '乙') await wait
    bot.settings.contextTurns = botId === '甲' ? 2 : botId === '丁' ? 20 : 3
    if (botId === '丙') bot.settings.contextTokens = 1
    return bot
  }, reply, undefined, undefined, userSeq)
  await new Promise<void>(resolve => setImmediate(resolve))
  run.retainMembers(new Set(['甲', '乙', '丙']))
  expect(read).not.toHaveBeenCalled()
  release()
  await run.done
  expect(read.mock.calls).toEqual([[id, 3, undefined]])
  expect(prepare).toHaveBeenCalledOnce()
  expect(windows).toHaveBeenCalledTimes(3)
  expect(reply.mock.calls.map(([, turn]) => turn.messages.map(m => m.seq))).toEqual([[3, 4], [1, 2, 3, 4], [4]])
  expect(store.usage().summary(id).rounds).toMatchObject([{ userSeq, tokens: 3, cost: null }])
})

it('reuses the prepared current user message across sequential batches and review rounds', async () => {
  const { store, room } = setup({ members: members.slice(0, 2), rounds: 2 })
  const prepare = vi.spyOn(context, 'prepareMessages')
  const seen: Message[] = []
  await startDiscussion(room, [], store, open, async (_, turn) => {
    seen.push(turn.messages[0]!)
    return { text: '继续', continueDiscussion: true }
  }).done
  expect(prepare).toHaveBeenCalledOnce()
  expect(seen).toHaveLength(4)
  expect(new Set(seen).size).toBe(1)
})

it('waits for shared preparation after stop and skips dispatch for every cancelled member', async () => {
  const { store, room } = setup({ parallel: 2 })
  let release!: () => void
  const wait = new Promise<void>(resolve => { release = resolve })
  const prepare = vi.spyOn(context, 'prepareMessages').mockImplementation(async rows => { await wait; return rows })
  const windows = vi.spyOn(context, 'recentMessages')
  const reply = vi.fn<GroupRunner>()
  const run = startDiscussion(room, [], store, open, reply)
  await vi.waitFor(() => expect(prepare).toHaveBeenCalledOnce(), { interval: 2 })
  run.controller.abort()
  expect(run.speakers).toEqual([])
  release()
  await run.done
  expect(windows).not.toHaveBeenCalled()
  expect(reply).not.toHaveBeenCalled()
})

it('keeps a finished answer visible without approvals through removal and stop until the batch commits', async () => {
  const { store, room, id } = setup({ parallel: 2 })
  const signals = new Map<string, AbortSignal>()
  let release!: () => void, late!: () => void
  const wait = new Promise<void>(resolve => { release = resolve })
  const run = startDiscussion(room, [], store, open, async (bot, _, signal, progress) => {
    signals.set(bot.botId, signal)
    progress!({ text: '草稿', tool: 'read' })
    if (bot.botId === '甲') {
      late = () => progress!({ text: '迟到' })
      return { text: '甲的结论' }
    }
    await wait
    progress!({ text: '已取消' })
    return { text: '乙的结论', usage: { tokens: 2 } }
  })
  await vi.waitFor(() => expect(run.speakers).toMatchObject([
    { botId: '甲', stage: 'done' }, { botId: '乙', cwd: '/bots/乙', sessionPath: '/bots/乙/session' }
  ]), { interval: 2 })
  late()
  const finished = run.speakers[0]
  expect(finished).toMatchObject({ botId: '甲', text: '甲的结论' })
  expect(finished).not.toHaveProperty('sessionPath')
  expect(finished).not.toHaveProperty('tool')
  run.retainMembers(new Set(['乙']))
  expect(run.speakers.map(s => s.botId)).toEqual(['甲', '乙'])
  run.controller.abort()
  expect(run.speakers).toEqual([finished])
  expect(signals.get('甲')?.aborted).toBe(false)
  expect(signals.get('乙')?.aborted).toBe(true)
  expect(store.recent(id, 1)).toHaveLength(1)
  release()
  await run.done
  expect(run.speakers).toEqual([])
  expect(store.recent(id, 1).map(m => m.text)).toEqual(['开始', '甲的结论'])
  expect(store.usage().summary(id).tokens).toBe(2)
})

it('cancels a removed member independently, excludes rejoining members and stops all remaining direct speakers', async () => {
  const targets = [...members, { name: '戊', botId: '戊', duty: '' }]
  const { store, room, id } = setup({ parallel: 2, rounds: 3, mode: 'host', members: targets })
  const active = new Map<string, AbortSignal>()
  const reply: GroupRunner = async (bot, turn, signal) => {
    active.set(bot.botId, signal)
    if (bot.botId === '乙') return { text: turn.phase }
    await new Promise<void>(resolve => signal.addEventListener('abort', () => resolve()))
    return { text: '迟到', usage: { tokens: 3 } }
  }
  const run = startDiscussion(room, targets, store, open, reply)
  await vi.waitFor(() => expect(active.size).toBe(2), { interval: 2 })
  run.retainMembers(new Set(['乙', '丁', '戊']))
  run.retainMembers(new Set(targets.map(m => m.botId)))
  expect(active.get('甲')?.aborted).toBe(true)
  expect(active.get('乙')?.aborted).toBe(false)
  await vi.waitFor(() => expect(run.speakers.map(s => s.botId)).toEqual(['丁', '戊']), { interval: 2 })
  run.controller.abort()
  expect(run.speakers).toEqual([])
  await run.done
  expect(active.get('丁')?.aborted && active.get('戊')?.aborted).toBe(true)
  expect(store.recent(id, 1).map(m => m.text)).toEqual(['开始', 'direct'])
  expect(store.usage().summary(id).tokens).toBe(9)
})

it('assigns in parallel, summarizes after both workers and retries just the original failed role and prompt', async () => {
  const { store, room, id, messages } = setup({ mode: 'host', parallel: 2 })
  const turns: GroupTurn[] = []
  await startDiscussion(room, [], store, open, async (_, turn) => {
    turns.push(turn)
    if (turn.member.name === '丙') throw Object.assign(new Error('离线'), { usage: { tokens: 3, cost: 0.125 } })
    return { text: turn.phase === 'assign' ? '@丙 @乙' : turn.phase, usage: { tokens: 2, cost: 0.25 } }
  }).done
  expect(turns.map(t => [t.phase, t.messages.length])).toEqual([['assign', 1], ['work', 2], ['work', 2], ['summary', 3]])
  const retry = messages.find(m => m.notice)!
  expect(retry).toMatchObject({ botId: '丙', retry: { phase: 'work', userSeq: 1 }, round: 1 })
  store.append(id, '新话题')
  const read = vi.spyOn(store, 'recent')
  await startDiscussion(room, [], store, open, async () => { throw new Error('仍然离线') }, undefined, retry).done
  await startDiscussion(room, [], store, open, async (_, turn) => {
    turns.push(turn)
    return { text: '补充', usage: { tokens: 1 } }
  }, undefined, messages.at(-1)).done
  expect(read).toHaveBeenCalledTimes(2)
  expect(turns).toHaveLength(5)
  expect(turns.at(-1)?.member.botId).toBe('丙')
  expect(turns.at(-1)?.phase).toBe('work')
  expect(turns.at(-1)?.messages.map(m => m.text)).toEqual(['开始', '@丙 @乙'])
  const usage = store.usage().summary(id)
  expect(store.usage().cost(id)).toBe(0.875)
  expect(usage).toMatchObject({ tokens: 10, cost: 0.875, partial: true,
    rounds: [{ userSeq: 1, round: 1, tokens: 10, cost: 0.875, partial: true }] })
  expect(usage.members.find(m => m.botId === '甲')).toEqual({ botId: '甲', tokens: 4, cost: 0.5 })
})

it('skips history when all opens fail and spends only known amounts before the next batch', async () => {
  const { store, room, id, messages } = setup({ budget: 0.25 })
  const read = vi.spyOn(store, 'recent')
  const reply = vi.fn<GroupRunner>(async bot => ({ text: bot.botId,
    usage: bot.botId === '乙' ? { tokens: 2 } : { tokens: 3, cost: 0.25 } }))
  await startDiscussion(room, [], store, async botId => {
    if (botId === '甲') throw new Error('离线')
    return open(botId)
  }, reply, undefined, undefined, 1).done
  expect(read).toHaveBeenCalledTimes(2)
  expect(messages[1]).toMatchObject({ botId: '甲', retry: { phase: 'discuss', userSeq: 1 } })
  expect(reply.mock.calls.map(([bot]) => bot.botId)).toEqual(['乙', '丙'])
  expect(messages.at(-1)?.text).toContain('预算')
  expect(store.usage().summary(id)).toMatchObject({ tokens: 5, cost: 0.25, partial: true })
})

it('applies the room budget between batches including passes and clears all totals on deletion', async () => {
  const { store, room, id, messages } = setup({ parallel: 2, rounds: 3, budget: 0.75, members: members.slice(0, 2) })
  const reply = vi.fn<GroupRunner>(async bot => ({ text: bot.botId === '甲' ? '待核对' : '', continueDiscussion: true, usage: { tokens: 4, cost: 0.25 } }))
  await startDiscussion(room, [], store, open, reply).done
  expect(reply).toHaveBeenCalledTimes(4)
  expect(messages.at(-1)?.text).toContain('预算')
  store.append(id, '继续')
  await startDiscussion(room, [], store, open, reply).done
  expect(reply).toHaveBeenCalledTimes(4)
  expect(store.usage().summary(id).rounds).toEqual([
    { userSeq: 1, round: 1, tokens: 8, cost: 0.5 }, { userSeq: 1, round: 2, tokens: 8, cost: 0.5 }
  ])
  db.prepare('DELETE FROM rooms WHERE id=?').run(id)
  expect(store.usage().summary(id)).toEqual({ tokens: 0, cost: 0, members: [], rounds: [] })
})
