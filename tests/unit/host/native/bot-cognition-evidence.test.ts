import { expect, it } from 'vitest'
import { commitExtraction, observeMemories, refine } from '../../../../src/main/bots/evolution/evidence'
import type { BotOperation, Fact } from '../../../../src/shared/bots'

it('submits all observations for a user entry together before committing at the oldest input time', async () => {
  const calls: BotOperation[] = []
  const changes = [{ operation: 'remember' as const, content: '经历', weight: 30, confidence: 60 }]
  await commitExtraction(async op => calls.push(op), [
    { id: 'a', role: 'user', time: 12, text: '甲', parentId: null },
    { id: 'b', role: 'user', time: 18, text: '乙', parentId: 'a', peers: ['bot:b'], linkPeers: ['bot:c'] }
  ], changes, [
    { entryId: 'b', contacts: { people: [{ id: 'bot:b' }] } },
    { entryId: 'b', contacts: { links: [{ from: 'bot:b', to: 'bot:c', label: '朋友', status: 'reported' }] } }
  ], new AbortController().signal)
  expect(calls).toEqual([
    { action: 'people', source: { extraction: 'b', evidenceAt: 18, peers: ['bot:b'], linkPeers: ['bot:c'] },
      update: { people: [{ id: 'bot:b' }], links: [{ from: 'bot:b', to: 'bot:c', label: '朋友', status: 'reported' }] } },
    { action: 'commit', changes, evidenceAt: 12 }
  ])
})

it('retains original memory revisions and checks idle between reflection sources', async () => {
  const calls: BotOperation[] = []
  const facts: Fact[] = [{ id: 'a', content: '甲', weight: 20, confidence: 40, evidenceAt: 8, revision: 3 },
    { id: 'b', content: '乙', weight: 22, confidence: 50, revision: 2 }]
  const merged = await refine(async op => calls.push(op), facts, [{ keepId: 'a', content: '甲乙', mergeIds: ['b'] }])
  expect(merged).toEqual([['a', 'b']])
  expect(calls[0]).toMatchObject({ action: 'commit', sources: [{ id: 'a', revision: 3 }, { id: 'b', revision: 2 }] })
  await observeMemories(async op => calls.push(op), facts, [
    { memoryId: 'b', people: [{ id: 'other' }] }, { memoryId: 'a', people: [{ id: 'user' }] }
  ], () => calls.length === 1)
  expect(calls).toHaveLength(2)
  expect(calls[1]).toMatchObject({ action: 'people', source: { memory: 'a', revision: 3, evidenceAt: 8 } })
})
