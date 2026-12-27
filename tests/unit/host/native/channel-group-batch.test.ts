import { afterEach, expect, it, vi } from 'vitest'
import { GroupBatches } from '../../../../src/main/bots/channels/group-batch'
import type { Entry } from '../../../../src/main/bots/channels/group-window'
import { groupSettings } from '../../../../src/main/bots/channels/settings'

function entry(seq: number, optionalReply = true, conversation = 'room'): Entry {
  return { seq, message: { id: String(seq), sender: String(seq), conversation, kind: 'group', text: String(seq), optionalReply } }
}

function setup() {
  vi.useFakeTimers({ now: 0 })
  const settings = groupSettings({ groupMode: 'auto' })
  const sent: Entry[][] = []
  const batches = new GroupBatches(() => settings, entries => sent.push(entries))
  return { batches, sent, settings }
}

afterEach(() => { vi.useRealTimers() })

it('waits five seconds from the first ordinary message in each room', () => {
  const { batches, sent } = setup()
  batches.push(entry(1))
  vi.advanceTimersByTime(4000)
  batches.push(entry(2))
  batches.push(entry(3, true, 'other'))
  vi.advanceTimersByTime(999)
  expect(sent).toHaveLength(0)
  vi.advanceTimersByTime(1)
  expect(sent[0].map(e => e.seq)).toEqual([1, 2])
  vi.advanceTimersByTime(3999)
  expect(sent).toHaveLength(1)
  vi.advanceTimersByTime(1)
  expect(sent[1].map(e => e.seq)).toEqual([3])
})

it('switches to two seconds from the first mention even across the original deadline', () => {
  const { batches, sent } = setup()
  batches.push(entry(1))
  vi.advanceTimersByTime(4000)
  batches.push(entry(2))
  batches.push(entry(3, false))
  vi.advanceTimersByTime(1000)
  batches.push(entry(4, false))
  vi.advanceTimersByTime(500)
  batches.push(entry(5))
  vi.advanceTimersByTime(499)
  expect(sent).toHaveLength(0)
  vi.advanceTimersByTime(1)
  expect(sent[0].map(e => e.seq)).toEqual([1, 2, 3, 4, 5])
})

it('starts the mention wait on the first in-place upgrade and preserves journal order', () => {
  const { batches, sent } = setup()
  batches.push(entry(1))
  batches.push(entry(2))
  vi.advanceTimersByTime(4000)
  batches.mention(entry(1, false).message)
  vi.advanceTimersByTime(500)
  batches.push(entry(3))
  vi.advanceTimersByTime(500)
  batches.mention(entry(1, false).message)
  vi.advanceTimersByTime(999)
  expect(sent).toHaveLength(0)
  vi.advanceTimersByTime(1)
  expect(sent[0].map(e => [e.seq, e.message.optionalReply])).toEqual([[1, false], [2, true], [3, true]])
})

it('recalculates from surviving entries, applies zero waits immediately and cancels empty rooms', () => {
  const { batches, sent, settings } = setup()
  batches.push(entry(1, false))
  batches.push(entry(2))
  batches.remove(e => e.seq === 1)
  vi.advanceTimersByTime(3000)
  expect(sent).toHaveLength(0)
  settings.mergeSeconds = 0
  batches.remove(() => false)
  expect(sent[0].map(e => e.seq)).toEqual([2])
  batches.push(entry(3, false))
  batches.remove(() => true)
  expect(vi.getTimerCount()).toBe(0)
  settings.mentionSeconds = 0
  batches.push(entry(4, false))
  expect(sent[1].map(e => e.seq)).toEqual([4])
  vi.advanceTimersByTime(8000)
  expect(sent).toHaveLength(2)
})
