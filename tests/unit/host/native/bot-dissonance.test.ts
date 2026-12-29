import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { dissonanceContext, introspect, recordDissonance } from '../../../../src/main/bots/evolution/dissonance'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { toolMind } from '../../../../src/shared/bots'

const tension = { expected: '先核实', actual: '先行动' }

it('shares only the abstract choice and keeps a newer conflict when a reflection returns late', () => {
  const rhythm = recover()
  recordDissonance(rhythm, { ...tension, actual: '群内原话' }, 1)
  expect(dissonanceContext(rhythm)).toBeUndefined()
  recordDissonance(rhythm, { ...tension, room: '群内原话' }, 2)
  expect(dissonanceContext(rhythm)).toEqual([{ ...tension, status: '待自省' }])
  expect(JSON.stringify(rhythm)).not.toContain('群内原话')
  const prior = recover(rhythm)
  recordDissonance(rhythm, tension, 3)
  const result = { expected: tension.expected, memoryId: 'a', result: '释怀' }
  introspect(rhythm, prior, result, ['a'])
  expect(rhythm.dissonance).toEqual([{ ...tension, status: '待自省', at: 3 }])
  introspect(rhythm, recover(rhythm), result, ['other'])
  expect(dissonanceContext(rhythm)).toEqual([{ ...tension, status: '存疑' }])
  introspect(rhythm, recover(rhythm), { ...result, result: '试改' }, ['a'])
  expect(dissonanceContext(rhythm)).toEqual([{ ...tension, status: '试改' }])
  introspect(rhythm, recover(rhythm), result, ['a'])
  expect(dissonanceContext(rhythm)).toBeUndefined()
})

it('reconsiders a pending discrepancy once in quiet reflection without inventing growth evidence', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-dissonance-'))
  try {
    const path = join(root, 'reflection.json')
    const rhythm = recover()
    recordDissonance(rhythm, tension, rhythm.at)
    await writeFile(path, JSON.stringify({ rhythm, recent: [] }))
    const publish = vi.fn()
    const agent = botState(root, async op => {
      if (op.action === 'reflect') return []
      if (op.action === 'cognition') return { revision: 0, social: [], character: [], strategy: [] }
      throw new Error(op.action)
    }, () => 0)
    const stage = vi.fn(async (role: string, _prompt: string, input: object) => {
      if (role === 'decision') expect(input).toMatchObject({ dissonance: [{ ...tension, status: '待自省' }] })
      return JSON.stringify({ speak: true, message: '询问', insights: [{}] })
    })
    await agent.review(stage, true, publish, () => true, toolMind)
    expect(stage).not.toHaveBeenCalled()
    const mind = { ...toolMind, personality: true, values: true }
    await agent.review(stage, true, publish, () => true, mind)
    await agent.review(stage, true, publish, () => true, mind)
    expect(stage).toHaveBeenCalledTimes(3)
    expect(publish).not.toHaveBeenCalled()
    expect(JSON.parse(await readFile(path, 'utf8')).rhythm.dissonance[0].status).toBe('存疑')
  } finally { await rm(root, { recursive: true, force: true }) }
})
