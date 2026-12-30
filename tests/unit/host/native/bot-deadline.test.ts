import { expect, it } from 'vitest'
import { compareDeadline, isDue } from '../../../../src/main/bots/autonomy/deadline'
import { dueGoal, goalCues } from '../../../../src/main/bots/autonomy/goal-schedule'
import { reviseGoal } from '../../../../src/main/bots/evolution/goals'
import { noteOccasion, occasionCues } from '../../../../src/main/bots/evolution/occasions'
import type { Rhythm } from '../../../../src/main/bots/evolution/rhythm'

it('keeps future reviews for the clock and ranks only eligible deadlines for this thought', () => {
  const now = +new Date('2026-05-20T08:30')
  const rhythm: Rhythm = { at: now, topics: [] }
  const goal = (intent: string, priority: number, offset: number) => reviseGoal(rhythm, {
    operation: 'create', intent, priority, reviewSeconds: 60, stages: [{ title: '整理', criterion: '列出清单' }]
  }, now - 60_000 + offset)!
  const next = goal('明天的安排', 5, 1)
  goal('整理资料', 4, 0)
  const first = goal('整理笔记', 4, -1)
  goal('写日记', 1, -2)
  goal('已经排期', 5, -3).scheduled = 'wake'
  goal('暂停', 5, -4).status = 'paused'
  const quote = '九点开会，提前半小时准备'
  noteOccasion(rhythm, { operation: 'set', label: '开会', date: '2026-05-20', leadMinutes: 30, quote }, 'msg', quote)

  const goals = goalCues(rhythm)
  expect(goals).toHaveLength(4)
  expect(goals[0]).toMatchObject({ kind: 'goal', key: next.id, at: now + 1, priority: 5, strength: 100 })
  const due = [...goals, ...occasionCues(rhythm, now)].filter(cue => isDue(cue.at, now)).sort(compareDeadline)
  expect(due[0]?.key).toBe(first.id)
  expect(due.at(-1)).toMatchObject({ kind: 'occasion', at: now, label: expect.stringContaining('临近') })
  expect(dueGoal(rhythm, now)).toBe(first)
  expect(dueGoal(rhythm, now + 1)).toBe(next)
})
