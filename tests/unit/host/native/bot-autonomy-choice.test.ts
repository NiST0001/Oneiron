import { expect, it } from 'vitest'
import { activityPrompt, decideActivity, type Activity } from '../../../../src/main/bots/autonomy/decision'
import { thinkingNotes } from '../../../../src/main/bots/thinking/deliberation'

it('maps legacy reflection choices onto the same private, immediate and deferred paths', () => {
  expect(decideActivity({})).toEqual({ kind: 'silent' })
  expect(decideActivity({ speak: true })).toEqual(decideActivity({ activity: { mode: 'now', target: 'private' } }))
  expect(decideActivity({ speak: true })).toEqual({ kind: 'now', privateOnly: true, intent: '' })
  const activity = { intent: ' 清点 ', goalId: 'g' }
  expect(decideActivity({ speak: false, activity: { mode: 'now', ...activity } }))
    .toEqual({ kind: 'now', privateOnly: false, intent: '清点', goalId: 'g' })
  expect(decideActivity({ speak: false, activity: { seconds: 30, ...activity } }))
    .toEqual({ kind: 'later', seconds: 30, intent: '清点', goalId: 'g' })
})

it('keeps explicit silence, conflicting choices and malformed activities silent', () => {
  const silent = { kind: 'silent' }
  expect(decideActivity({ endTurn: true, activity: { mode: 'now' } }, true)).toEqual(silent)
  expect(decideActivity({ speak: true, activity: { mode: 'silent' } })).toEqual(silent)
  expect(decideActivity({ speak: true, activity: { mode: 'now', intent: '检查' } })).toEqual(silent)
  expect(decideActivity({ activity: { mode: 'now', target: 'private' } }, true)).toEqual(silent)
  const invalid: Activity[] = [{}, { mode: 'now', intent: ' ' }, { mode: 'now', intent: '查', seconds: 1 },
    { mode: 'later', seconds: 1 }, { mode: 'later', intent: '查', seconds: 0 },
    { mode: 'later', intent: '查', seconds: 0.5 }, { mode: 'later', intent: '查', seconds: 1, target: 'private' }]
  for (const activity of invalid) expect(decideActivity({ activity })).toEqual(silent)
})

it('keeps the scheduled action plan and separates private choices from action text', () => {
  const original = { kind: 'now', privateOnly: false, intent: '' }
  expect(decideActivity(thinkingNotes('{"goal":"执行"}', false, true), true)).toEqual(original)
  const now = thinkingNotes('{"goal":"执行","activity":{"mode":"now"}}', false, true)
  expect(now.output).toBe('目标：执行')
  expect(decideActivity(now, true)).toEqual(original)
  const activity = { mode: 'later', intent: '复查', seconds: 60 }
  const raw = JSON.stringify({ task: '检查', activity, psyche: { note: '挂念' } })
  const custom = thinkingNotes(raw, true, true)
  expect(custom.output).toBe('{"task":"检查"}')
  expect(decideActivity(custom, true)).toEqual({ kind: 'later', intent: '复查', seconds: 60 })
  expect(thinkingNotes(JSON.stringify({ activity }), false, true).formatError).toBeUndefined()
  expect(thinkingNotes(JSON.stringify({ activity, perceptionRequest: '核对' }), false, true).activity).toBeUndefined()
  expect(thinkingNotes(raw, false).activity).toBeUndefined()
  expect(thinkingNotes(JSON.stringify({ activity }), true).output).toBe(JSON.stringify({ activity }))
})

it('offers private speech only to eligible reflections and leaves scheduled speech to the action agent', () => {
  expect(activityPrompt(true, false)).toContain('private')
  expect(activityPrompt(true, false)).not.toContain('later')
  expect(activityPrompt(false, false)).not.toContain('now')
  const wake = activityPrompt(true, true, true)
  expect(wake).not.toContain('private')
  for (const mode of ['silent', 'now', 'later']) expect(wake).toContain(mode)
})
