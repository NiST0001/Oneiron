import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'

const account = JSON.stringify(['a', 'onebot12', '1'])
const group = { kind: 'group' as const, conversation: 'room', sender: 'x', nickname: '小明', timestamp: 10, id: '1', text: 'hello' }

it('restores direct quotes and excludes later answers and continuations on retry', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  const journal = new ChannelJournal(root)
  try {
    const direct = { ...group, kind: 'direct' as const, conversation: 'x' }
    const first = journal.receive(account, direct)!
    journal.mark(first, 'sent', '', 'original answer', '', '2')
    journal.outgoing(account, { kind: 'user', id: 'x' }, '3', 'post')
    journal.receive(account, { ...group, conversation: 'x', text: 'group' }, true)
    const seq = journal.receive(account, { ...direct, id: '4', quoteId: '2' })!
    journal.mark(seq, 'pending')
    journal.mark(journal.receive(account, { ...direct, id: '5' })!, 'more', '', 'later', 'later rest', '6')
    const restored = journal.retry(account, seq)
    const read = (quoteId = restored.quoteId) => journal.history(account, { ...restored, quoteId }, 8, 'a', 'Bot', seq)
    expect(read()).toMatchObject({ quote: { seq: first * 2 + 1, name: 'Bot', text: 'original answer' }, rest: '' })
    expect(read().messages.map(m => m.text)).toEqual(['hello', 'original answer', 'post'])
    expect(read('1').quote).toMatchObject({ name: '小明', text: 'hello' })
    expect(read('3').quote).toMatchObject({ name: 'Bot', text: 'post', seq: read().messages.at(-1)!.seq })
    expect(read('6').quote).toBeUndefined()
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('keeps observations out of recovery and resolves group quotes without exposing pending attachments', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  let journal = new ChannelJournal(root)
  try {
    const media = [{ name: 'a.png', url: 'https://private.invalid', mime: 'image/png' }]
    journal.receive(account, { ...group, media }, true)
    expect(journal.receive(account, group)).toBeUndefined()
    const queued = { ...group, id: '2', quoteId: '1', media }
    const seq = journal.receive(account, queued)!
    journal.close()
    journal = new ChannelJournal(root)
    expect(journal.pending(account).map(m => m.seq)).toEqual([seq])
    expect(JSON.stringify(journal.readGroup(account, { operation: 'recent', room: 'room' }, []))).not.toContain('private.invalid')
    expect(journal.retry(account, seq)).toMatchObject(queued)
    journal.mark(seq, 'sent', '', 'answer', '', '3')
    journal.outgoing(account, { kind: 'group', id: 'room' }, '4', 'post')
    expect(journal.quote(account, 'room', '1', [])).toMatchObject({ state: 'observed', text: 'hello' })
    expect(journal.quote(account, 'room', '2', [])).toMatchObject({ quoteId: '1', name: '小明' })
    expect(journal.quote(account, 'room', '3', [])).toMatchObject({ id: '3', sender: '', answer: 'answer' })
    expect(journal.quote(account, 'room', '4', [])).toMatchObject({ id: '4', answer: 'post' })
    expect(journal.quote(account, 'room', '3', ['x'])).toBeUndefined()
    expect(journal.quote(account, 'other', '2', [])).toBeUndefined()
    expect(await readFile(await journal.export(account, root), 'utf8')).not.toContain('private.invalid')
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('resolves quoted replies outside a page and fills context at the end of the room', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  const journal = new ChannelJournal(root)
  try {
    const original = journal.receive(account, group)!
    journal.mark(original, 'sent', '', 'reply text', '', 'reply')
    journal.receive(account, { ...group, id: '2', sender: 'y', quoteId: '1' }, true)
    const seq = journal.receive(account, { ...group, id: '3', sender: 'y', quoteId: 'reply' }, true)!
    const recent = { operation: 'recent' as const, room: 'room', limit: 2 }
    expect(journal.readGroup(account, recent, [])).toMatchObject({ messages: [
      { quote: { seq: original, sender: 'x', text: 'hello' } },
      { quote: { seq: original, sender: '', text: 'reply text' } }
    ] })
    expect(JSON.stringify(journal.readGroup(account, recent, ['x']))).not.toContain('reply text')
    expect(journal.readGroup(account, { ...recent, operation: 'context', seq, limit: 3 }, []))
      .toMatchObject({ messages: [{ id: '1' }, { id: '2' }, { id: '3' }] })
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('resolves each delivered QQ segment after reopening without adding turns or exposing the remainder', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  let journal = new ChannelJournal(root)
  try {
    const original = journal.receive(account, group)!
    const parts = [{ id: 'a', text: '首段' }, { id: 'b', text: '后段' }, { id: 'c', text: '请发送「继续」' }]
    journal.mark(original, 'more', '', '首段后段', '未发送', parts)
    journal.close()
    journal = new ChannelJournal(root)
    for (const { id, text } of parts) {
      expect(journal.quote(account, 'room', id, [])).toMatchObject({ id, answer: text, sender: '', quoteId: '1' })
    }
    expect(journal.quote(account, 'room', 'b', ['x'])).toBeUndefined()
    expect(journal.quote(account, 'room', 'b', [], original)).toBeUndefined()
    journal.receive(account, { ...group, id: '2', sender: 'y', quoteId: 'b' }, true)
    expect(journal.readGroup(account, { operation: 'recent', room: 'room' }, [])).toMatchObject({ messages: [
      { answer: '首段后段' }, { quote: { seq: original, sender: '', text: '后段' } }
    ] })
    journal.clear(account)
    journal.receive(account, group, true)
    expect(journal.quote(account, 'room', 'b', [])).toBeUndefined()
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('resolves QQ ref_idx for single, split, partially sent and proactive group messages after reopening', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  const qq = JSON.stringify(['a', 'qq', '1'])
  let journal = new ChannelJournal(root)
  try {
    const single = journal.receive(qq, { ...group, messageIndex: 'input==' })!
    journal.mark(single, 'sent', '', '单条', '', [{ id: 'a', text: '单条', refIdx: 'a==' }])
    const split = journal.receive(qq, { ...group, id: '2' })!
    journal.mark(split, 'sent', '', '首段后段', '', [
      { id: 'b', text: '首段', refIdx: 'b==' }, { id: 'c', text: '后段', refIdx: 'c==' }
    ])
    const partial = journal.receive(qq, { ...group, id: '3' })!
    journal.mark(partial, 'failed', '', '已发送', '', [{ id: 'd', text: '已发送', refIdx: 'd==' }])
    journal.outgoing(qq, { kind: 'group', id: 'room' }, 'e', '主动', 'e==')
    journal.close()
    journal = new ChannelJournal(root)
    expect(journal.quote(qq, 'room', 'input==', [])).toMatchObject({ id: '1', sender: 'x', text: 'hello' })
    for (const [id, answer] of Object.entries({ a: '单条', b: '首段', c: '后段', d: '已发送', e: '主动' })) {
      const ref = id + '=='
      expect(journal.quote(qq, 'room', ref, [])).toMatchObject({ id, answer, sender: '', state: 'outbound' })
      expect(journal.quote(qq, 'room', ref, [])).toEqual(journal.quote(qq, 'room', id, []))
      expect(journal.quote(account, 'room', ref, [])).toBeUndefined()
      expect(journal.quote(qq, 'other', ref, [])).toBeUndefined()
    }
    expect(journal.quote(qq, 'room', 'c==', ['x'])).toBeUndefined()
    expect(journal.quote(qq, 'room', 'd==', [], partial)).toBeUndefined()
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('keeps already read in-flight messages read when clearing newer history', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  const journal = new ChannelJournal(root)
  try {
    const first = journal.receive(account, group)!
    journal.mark(first, 'running')
    journal.receive(account, { ...group, id: '2' }, true)
    const read = () => journal.readGroup(account, { operation: 'unread', room: 'room' }, [])
    expect(read()).toMatchObject({ messages: [{ id: '1' }, { id: '2' }] })
    journal.receive(account, { ...group, id: '3' })
    journal.clear(account)
    expect(journal.activity(account).map(m => m.state)).toEqual(['queued', 'running'])
    expect(read()).toMatchObject({ messages: [{ id: '3' }] })
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('reads the oldest unseen group rows per account and room, independently of lookups and searches', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-journal-'))
  let journal = new ChannelJournal(root)
  try {
    journal.receive(account, { ...group, kind: 'direct', id: 'private' }, true)
    journal.receive('other', group, true)
    journal.receive(account, { ...group, conversation: 'other' }, true)
    journal.receive(account, { ...group, sender: 'blocked' }, true)
    const first = journal.receive(account, group, true)!
    const next = journal.receive(account, { ...group, id: '2', timestamp: 11, nickname: '明' })!
    journal.mark(next, 'merged')
    journal.outgoing(account, { kind: 'group', id: 'room' }, '3', 'post')
    const unread = { operation: 'unread' as const, room: 'room', limit: 1 }
    const read = () => journal.readGroup(account, unread, ['blocked'])
    expect(journal.groupIds(account)).toEqual(['room', 'other'])
    expect(journal.groupRows(account, 'room', next, 10, 2, ['blocked']).map(r => r.seq)).toEqual([first])
    expect(journal.groupRows(account, 'room', next, 11, 2, [])).toEqual([])
    expect(journal.readGroup(account, { ...unread, operation: 'members', limit: 5 }, ['blocked']))
      .toMatchObject({ members: [{ sender: 'x', name: '明' }] })
    expect(journal.readGroup(account, { ...unread, operation: 'search', query: 'HELLO' }, ['blocked']))
      .toMatchObject({ messages: [{ seq: next }] })
    expect(journal.readGroup(account, { ...unread, operation: 'context', seq: next, limit: 3 }, ['blocked']))
      .toMatchObject({ messages: [{ seq: first }, { seq: next }, { state: 'outbound' }] })
    expect(read()).toMatchObject({ messages: [{ seq: first }] })
    journal.close()
    journal = new ChannelJournal(root)
    expect(read()).toMatchObject({ messages: [{ seq: next, state: 'merged' }] })
    expect(read()).toMatchObject({ messages: [] })
    expect(journal.readGroup(account, { ...unread, room: 'other' }, [])).toMatchObject({ messages: [{ id: '1' }] })
    journal.clear(account)
    journal.receive(account, group, true)
    expect(read()).toMatchObject({ messages: [{ id: '1' }] })
    expect(journal.readGroup('other', unread, [])).toMatchObject({ messages: [{ id: '1' }] })
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})
