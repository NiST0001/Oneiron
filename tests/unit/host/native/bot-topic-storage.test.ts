import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { botState, thoughtStatus } from '../../../../src/main/bots/evolution/reflection'

it('merges legacy interests and urges on the next event and restores both status views', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-topic-'))
  try {
    const path = join(root, 'reflection.json')
    const topic = '天体观测'
    const legacy = JSON.stringify({ recent: [], rhythm: {
      at: Date.now(),
      interests: [{ topic, strength: 30, sources: ['a', 'b'] }],
      urges: [{ topic, kind: '跟进', strength: 52, scheduled: 'w1', memoryId: 'c' }]
    } })
    await writeFile(path, legacy)
    await writeFile(join(root, 'wakeup.json'), JSON.stringify({ plans: [{ id: 'w1' }] }))
    const expected = {
      interests: [{ topic, strength: 30 }],
      urges: [{ topic, kind: '跟进', strength: 52, scheduled: 'w1', sources: ['c'] }]
    }
    expect(await thoughtStatus(root)).toMatchObject(expected)
    expect(await readFile(path, 'utf8')).toBe(legacy)

    const call = async () => undefined
    const state = botState(root, call)
    await state.observe('tool')
    const { rhythm } = JSON.parse(await readFile(path, 'utf8'))
    expect(rhythm.topics).toBeInstanceOf(Array)
    expect(rhythm.topics).toHaveLength(1)
    expect(rhythm).not.toHaveProperty('interests')
    expect(rhythm).not.toHaveProperty('urges')
    expect(await botState(root, call).status()).toMatchObject(expected)
  } finally { await rm(root, { recursive: true, force: true }) }
})
