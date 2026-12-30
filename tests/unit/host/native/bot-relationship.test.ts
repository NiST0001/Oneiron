import { expect, it } from 'vitest'
import { toolMind, type BotOperation, type PeopleUpdate } from '../../../../src/shared/bots'
import { deliberate, perceptionNotes, thinkingNotes } from '../../../../src/main/bots/thinking/deliberation'
import { remainingProposals, relationshipTool } from '../../../../src/main/bots/action/relationship-tool'
import { permissionExecutionCategories } from '../../../../src/main/tool-permissions'

it('queries the directory and commits tool edits independently of later action results', async () => {
  const calls: BotOperation[] = []
  const mind = { ...toolMind, people: true, network: true }
  const writes: PeopleUpdate[] = []
  const tool = relationshipTool(async op => {
    calls.push(op)
    return op.action === 'cognition' ? { contacts: { people: ['甲'] }, strategy: ['私有策略'] } : { events: ['如约交稿'] }
  }, () => mind, async (_, patch) => {
    writes.push(patch)
    return { people: ['user'], links: [['self', 'user']] }
  })
  const run = (input: Parameters<typeof tool.execute>[1]) => tool.execute('id', input, undefined, undefined, {} as never)
  const result = await run({ operation: 'lookup', query: '甲' })
  expect(JSON.stringify(result.content)).not.toContain('私有策略')
  expect(JSON.stringify(result.content)).toContain('甲')
  await run({ operation: 'history', personId: 'user', offset: 20 })
  const link = { from: 'self', to: 'user', label: '伙伴', status: 'confirmed' as const }
  await run({ operation: 'update', links: [{ ...link, trust: '信赖' }], people: [{ id: 'user', event: '如约交稿' }] })
  await run({ operation: 'update', links: [{ ...link, familiarity: '熟悉' }, { ...link, from: 'user', to: 'self' }] })
  expect(writes).toHaveLength(2)
  const pending = remainingProposals({ people: [{ id: 'user', impression: '旧' }], links: [link,
    { ...link, from: 'user', to: 'self' }] }, { people: ['user'], links: [['self', 'user']] })
  expect(pending?.people).toEqual([])
  expect(pending?.links).toMatchObject([{ from: 'user', to: 'self' }])
  expect(calls).toEqual([{ action: 'cognition', query: '甲' }, { action: 'relationship.history', person: 'user', offset: 20 }])
  for (const operation of ['lookup', 'history', 'update']) {
    expect(permissionExecutionCategories(tool.name, { operation }, '/')).toEqual([operation === 'update' ? 'write' : 'read'])
  }
  mind.network = false
  await expect(run({ operation: 'update', links: [link] })).rejects.toThrow('社会关系网络已关闭')
  mind.people = false
  await expect(run({ operation: 'lookup' })).rejects.toThrow('人物认知已关闭')
})

it('reports skipped updates and distinguishes partial saves from total failure', async () => {
  const tool = relationshipTool(async () => ({}), () => ({ ...toolMind, people: true }), async (_, patch) => ({
    people: patch.people!.filter(p => p.id === 'self').map(p => p.id), links: [],
    skipped: [{ id: 'missing', reason: '未找到档案' }]
  }))
  const run = (...ids: string[]) => tool.execute('id', { operation: 'update',
    people: ids.map(id => ({ id, name: '阿星' })) }, undefined, undefined, {} as never)
  await expect(run('missing')).rejects.toThrow('未找到档案')
  const result = await run('self', 'missing')
  expect(result.details).toMatchObject({ partial: true })
  expect(JSON.stringify(result.content)).toContain('未找到档案')
})

it('withdraws wrongly selected memories before the next decision', async () => {
  const fact = { id: 'x', revision: 1, content: '同名者的记录', confidence: 90, weight: 90 }
  const rounds: string[][] = []
  await deliberate(new AbortController().signal, async (question, _, ids) => {
    if (question) expect(ids).toEqual(['x'])
    return perceptionNotes(question ? '{"discardMemoryIds":["x"]}' : '{"memoryIds":["x"]}', new Date(), [fact], false)
  }, async (_, selected) => {
    rounds.push(selected.map(f => f.id))
    return thinkingNotes(rounds.length === 1 ? '{"perceptionRequest":"核对身份"}' : '{"goal":"完成"}', false)
  })
  expect(rounds).toEqual([['x'], []])
})

it('allows a custom decision to request another look and respects cancellation and group waiting', async () => {
  for (const cancel of [false, true]) {
    const controller = new AbortController()
    let decisions = 0
    const task = deliberate(controller.signal, async question => {
      if (question && cancel) controller.abort()
      return perceptionNotes(question ? '{"waitSeconds":3}' : '{"dialogue":["甲"]}', new Date(), [], false, true)
    }, async () => {
      decisions++
      return thinkingNotes('{"perceptionRequest":"核对附件"}', true)
    })
    if (cancel) await expect(task).rejects.toMatchObject({ name: 'AbortError' })
    else await expect(task).resolves.toEqual({ waitSeconds: 3 })
    expect(decisions).toBe(1)
  }
})
