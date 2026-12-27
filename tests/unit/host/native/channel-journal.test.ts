import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'

const account = JSON.stringify(['a', 'napcat', '1'])
const group = { kind: 'group' as const, conversation: 'room', sender: 'x', nickname: '小明', timestamp: 10, id: '1', text: 'hello' }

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
