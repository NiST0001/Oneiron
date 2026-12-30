import { expect, it } from 'vitest'
import { noteOccasion, occasionCues, reviewOccasion } from '../../../../src/main/bots/evolution/occasions'
import type { Rhythm } from '../../../../src/main/bots/evolution/rhythm'

const at = (date: string) => new Date(date).getTime()
const meeting = { operation: 'set', label: '一起读书', date: '2026-03-20', time: '17:00', quote: '20 日下午五点一起读书' }

it('requires a quote from this private message and keeps one opportunity across lead time and due time', () => {
  const rhythm: Rhythm = { at: at('2026-03-01T10:00'), topics: [] }
  noteOccasion(rhythm, meeting, 'a', '上次的书呢？')
  noteOccasion(rhythm, meeting, '', meeting.quote)
  noteOccasion(rhythm, { ...meeting, date: '2026-02-29' }, 'b', meeting.quote)
  expect(occasionCues(rhythm, rhythm.at)).toEqual([])
  const request = { ...meeting, leadMinutes: 60 }
  noteOccasion(rhythm, request, 'c', `约好${meeting.quote}，提前一小时准备。`)
  const [cue] = occasionCues(rhythm, rhythm.at)
  expect(cue).toMatchObject({ at: at('2026-03-20T16:00'), label: expect.stringContaining('临近') })
  expect(occasionCues(rhythm, at('2026-03-20T17:00'))[0]).toMatchObject({ key: cue!.key, label: expect.stringContaining('到期') })
  expect(occasionCues(rhythm, at('2026-03-21T00:00'))).toEqual([])
  reviewOccasion(rhythm, cue!)
  noteOccasion(rhythm, request, 'c', meeting.quote)
  expect(occasionCues(rhythm, at('2026-03-20T17:00'))).toEqual([])
})

it('keeps a late-night appointment through the shared reflection interval', () => {
  const rhythm: Rhythm = { at: at('2026-03-20T12:00'), topics: [] }
  const quote = '今天 23:58 一起读书'
  noteOccasion(rhythm, { ...meeting, time: '23:58', quote }, 'late', quote)
  expect(occasionCues(rhythm, at('2026-03-21T00:07'))[0]?.at).toBe(at('2026-03-20T23:58'))
  expect(occasionCues(rhythm, at('2026-03-21T00:12'))).toEqual([])
})

it('keeps a revised opportunity when an earlier review returns, and respects plans and cancellation', () => {
  const rhythm: Rhythm = { at: at('2026-03-01T10:00'), topics: [] }
  noteOccasion(rhythm, meeting, 'a', meeting.quote)
  const [old] = occasionCues(rhythm, rhythm.at)
  const quote = '改到 19 日同一时间'
  noteOccasion(rhythm, { ...meeting, date: '2026-03-19', quote }, 'b', quote)
  reviewOccasion(rhythm, old!)
  expect(occasionCues(rhythm, rhythm.at)[0]?.at).toBe(at('2026-03-19T17:00'))
  rhythm.topics.push({ topic: '共读', aliases: [meeting.label], motives: [{ kind: '时机', strength: 40, scheduled: 'wake' }] })
  expect(occasionCues(rhythm, rhythm.at)).toEqual([])
  rhythm.topics = []
  noteOccasion(rhythm, { operation: 'cancel', label: meeting.label, quote: '取消共读' }, 'c', '取消共读')
  expect(occasionCues(rhythm, rhythm.at)).toEqual([])
})

it.each([
  ['yearly', '2000-02-29', '2099-01-01', '2104-02-29', '2108-02-29'],
  ['monthly', '2025-01-31', '2026-02-01', '2026-03-31', '2026-05-31'],
  ['weekly', '2026-03-01', '2026-03-03', '2026-03-08', '2026-03-15']
])('advances %s on the local calendar, skipping elapsed and missing dates', (repeat, date, today, first, next) => {
  const rhythm: Rhythm = { at: at(`${today}T10:00`), topics: [] }
  const quote = `${date} ${repeat}`
  noteOccasion(rhythm, { operation: 'set', label: '纪念', date, repeat, quote }, 'a', quote)
  const [cue] = occasionCues(rhythm, rhythm.at)
  expect(cue?.at).toBe(at(`${first}T09:00`))
  reviewOccasion(rhythm, cue!)
  expect(occasionCues(rhythm, cue!.at)[0]?.at).toBe(at(`${next}T09:00`))
})
