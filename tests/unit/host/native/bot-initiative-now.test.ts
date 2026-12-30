import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { initiative, type Immediate } from '../../../../src/main/bots/autonomy/initiative'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { thoughtDefaults, toolMind, type Bot } from '../../../../src/shared/bots'
import { ONEIRON_TOOLS } from '../../../../src/shared/capabilities'

const open = (root: string) => botState(root, async op => op.action === 'reflect'
  ? [{ id: 'm', revision: 1, content: '星图' }] : { revision: 0, character: [], social: [], strategy: [] }, () => 0)

it('hands off a due goal after saving the thought once, without a schedule or private reasoning', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-immediate-'))
  const at = Date.now(), clock = vi.spyOn(Date, 'now').mockReturnValue(at)
  try {
    const state = open(root), user = { person: 'user', replyId: 'a' }
    await state.observe('chat', { goal: { operation: 'create', intent: '整理星图', priority: 3, reviewSeconds: 60,
      stages: [{ title: '清点', criterion: '有完整清单' }, { title: '分类', criterion: '分组完毕' }] } }, [user], [], undefined, '整理星图')
    const goalId = (await state.outlook([[user]])).goals![0]!.id
    clock.mockReturnValue(at + 60000)
    const schedule = vi.fn(), publish = vi.fn(), stages: string[] = []
    const now = vi.fn(async (action: Immediate) => {
      expect(action).toEqual({ source: '长期目标', goalId, intent: '清点', decision: '核对目录', contact: { topic: '星图' } })
      const saved = open(root)
      expect((await saved.status()).thoughts).toMatchObject([{ summary: '准备清点', spoken: false }])
      const goal = (await saved.outlook([[user]])).goals![0]!
      expect(goal.index).toBe(0)
      expect(goal.scheduled).toBeUndefined()
    })
    await state.review(async role => {
      stages.push(role)
      return role === 'decision' ? JSON.stringify({ speak: false, plan: '核对目录', activity: { mode: 'now', goalId, intent: ' 清点 ' },
        psyche: { contact: { topic: '星图', extra: '私有' }, disclosure: '私有' }, links: ['私有'] }) : '{"thought":"准备清点","message":"你好"}'
    }, true, publish, () => true, toolMind, undefined, thoughtDefaults, at, { plans: [], schedule, now })
    expect(stages).toEqual(['understanding', 'decision', 'action'])
    expect(now).toHaveBeenCalledTimes(1)
    expect(schedule).not.toHaveBeenCalled()
    expect(publish).not.toHaveBeenCalled()
  } finally { clock.mockRestore(); await rm(root, { recursive: true, force: true }) }
})

it.each([
  [{ mode: 'now' }, 1, 0], [{ mode: 'later', seconds: 5 }, 0, 1], [{ seconds: 5 }, 0, 1],
  [{ mode: 'now', seconds: 5 }, 0, 0], [{ mode: 'now', goalId: 'missing' }, 0, 0],
  [{ mode: 'later', seconds: 0 }, 0, 0], [{ mode: 'unknown', seconds: 5 }, 0, 0]
] as const)('selects one activity path for %j', async (choice, immediate, later) => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-choice-'))
  try {
    const now = vi.fn(), schedule = vi.fn(async () => true)
    await open(root).review(async role => role === 'decision'
      ? JSON.stringify({ speak: false, activity: { ...choice, intent: '清点' } }) : '{}',
    true, vi.fn(), () => true, toolMind, undefined, thoughtDefaults, undefined, { plans: [], schedule, now })
    expect(now).toHaveBeenCalledTimes(immediate)
    expect(schedule).toHaveBeenCalledTimes(later)
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('rechecks the current profile, quiet hours, duplicate plans, tools and idle state before acting now', async () => {
  const base = { settings: { mode: 'cognition', reflection: 'proactive' }, embedding: {},
    wakeup: { enabled: true, quietStart: '', quietEnd: '', plans: [] } } as unknown as Bot
  let latest = base, idle = true, enabled = true
  const execute = vi.fn(), schedule = vi.fn(), action = { intent: '清点', decision: '核对目录' }
  const { activity } = initiative(base, async () => latest, () => idle,
    () => enabled ? [ONEIRON_TOOLS.wakeup] : [], schedule, vi.fn(), execute)
  const now = activity!.now!
  const hour = new Date().getHours()
  const time = (h: number) => String((h + 24) % 24).padStart(2, '0') + ':00'
  for (const change of [{ enabled: false }, { quietStart: time(hour - 1), quietEnd: time(hour + 2) },
    { plans: [{ id: 'w', at: Date.now(), intent: action.intent }] }]) {
    latest = { ...base, wakeup: { ...base.wakeup!, ...change } }
    await now(action)
  }
  latest = base
  enabled = false
  await now(action)
  enabled = true
  idle = false
  await now(action)
  expect(execute).not.toHaveBeenCalled()
  idle = true
  await now(action)
  expect(execute).toHaveBeenCalledExactlyOnceWith(action, base)
  expect(schedule).not.toHaveBeenCalled()
})
