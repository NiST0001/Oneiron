import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { thoughtDefaults, toolMind } from '../../../../src/shared/bots'

async function reflection() {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-reflection-choice-'))
  const state = botState(root, async op => op.action === 'reflect'
    ? [{ id: 'm', revision: 1, content: '星图' }] : { revision: 0, character: [], social: [], strategy: [] }, () => 0)
  return { state, root, cleanup: () => rm(root, { recursive: true, force: true }) }
}

it('keeps the original evidence through a review and delivers only the final private choice once', async () => {
  const { state, root, cleanup } = await reflection()
  try {
    const receipt = { id: 'sent', person: 'user', text: '今晚看星星吗？', at: Date.now() }
    const now = vi.fn(async () => ({ spoken: true, receipt })), schedule = vi.fn(), publish = vi.fn()
    const stages: string[] = []
    await state.review(async (role, _, input) => {
      stages.push(role)
      expect(input).toMatchObject({ memories: [{ id: 'm', content: '星图' }] })
      switch (stages.length) {
        case 1: return '发现星图'
        case 2: return JSON.stringify({ perceptionRequest: '核对日期', activity: { mode: 'later', intent: '延后', seconds: 60 } })
        case 3:
          expect(input).toMatchObject({ prior: '发现星图', perceptionRequest: '核对日期' })
          return '日期是今晚'
        case 4:
          expect(input).toMatchObject({ understanding: '发现星图\n回查：核对日期\n日期是今晚' })
          return JSON.stringify({ plan: '问候', activity: { mode: 'now', target: 'private' }, psyche: { contact: { topic: '星图' } } })
        default:
          expect(input).toMatchObject({ speak: true })
          return JSON.stringify({ thought: '今晚观星', message: receipt.text })
      }
    }, true, publish, () => true, toolMind, undefined, thoughtDefaults, undefined, { canPlan: false, plans: [], now, schedule })
    expect(stages).toEqual(['understanding', 'decision', 'understanding', 'decision', 'action'])
    const { thoughts, rhythm } = JSON.parse(await readFile(join(root, 'reflection.json'), 'utf8'))
    expect(thoughts).toMatchObject([{ summary: '今晚观星', spoken: true }])
    expect(rhythm?.receipts).toMatchObject([{ ...receipt, topic: '星图' }])
    expect(now).toHaveBeenCalledExactlyOnceWith({ intent: '主动私聊', decision: '问候', source: thoughts?.[0]?.source,
      contact: { topic: '星图' }, message: receipt.text })
    expect(publish).not.toHaveBeenCalled()
    expect(schedule).not.toHaveBeenCalled()
  } finally { await cleanup() }
})

it('keeps a declined private delivery silent without publishing a second time', async () => {
  const { state, cleanup } = await reflection()
  try {
    const now = vi.fn(async () => {}), publish = vi.fn()
    await state.review(async role => role === 'decision' ? '{"speak":true}' : '{"message":"你好"}',
      true, publish, () => true, toolMind, undefined, thoughtDefaults, undefined, { plans: [], now, schedule: vi.fn() })
    expect(now).toHaveBeenCalledOnce()
    expect(publish).not.toHaveBeenCalled()
    expect((await state.status()).thoughts).toMatchObject([{ spoken: false }])
  } finally { await cleanup() }
})

it.each(['now', 'later', 'silent'])('keeps reflection without tools or fallback speech for %s', async mode => {
  const { state, cleanup } = await reflection()
  try {
    const now = vi.fn(), publish = vi.fn(), schedule = vi.fn()
    await state.review(async role => role === 'decision'
      ? JSON.stringify({ activity: { mode, intent: '清点', ...(mode === 'later' && { seconds: 60 }) } })
      : '{"thought":"已整理","message":"你好"}', true, publish, () => true, toolMind, undefined, thoughtDefaults,
    undefined, { canPlan: false, plans: [], now, schedule })
    expect((await state.status()).thoughts).toMatchObject([{ summary: '已整理', spoken: false }])
    expect(now).not.toHaveBeenCalled()
    expect(schedule).not.toHaveBeenCalled()
    expect(publish).not.toHaveBeenCalled()
  } finally { await cleanup() }
})
