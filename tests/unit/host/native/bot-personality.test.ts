import { expect } from 'vitest'
import { withCognition, dbTest } from './cognition-db'
import { transaction } from '../../../../src/main/postgres/runtime'
import { botSettings, mindOf, toolMind, type BotOperation } from '../../../../src/shared/bots'
import { changeMind as apply, project, snapshot } from '../../../../src/main/bots/cognition/personality-store'
import { botState } from '../../../../src/main/bots/reflection'

const changeMind = (...[db, op, settings]: Parameters<typeof apply>) => transaction(db, () => apply(db, op, settings))
const mind = { ...toolMind, growth: true, personality: true }
const sample = (revision: number, target: number, ids = ['a', 'b']): Extract<BotOperation, { action: 'learn' }> => ({
  action: 'learn', revision, merged: [], facts: ids.map(id => ({ id, revision, content: `经历 ${id}`, weight: 50, confidence: 90 })),
  insights: [{ kind: 'growth', name: '探索', summary: '探索方式', sourceIds: ids, reason: '两次选择', target, impact: 1 }]
})

dbTest('separates two profiles, deduplicates evidence and resumes after lock and reset', async a => {
  await withCognition(async b => {
    await changeMind(a, sample(0, 1), mind)
    await changeMind(b, sample(0, -1), mind)
    const data = await snapshot(a), t = data.traits[0]!
    expect(t.value).toBeCloseTo(0.1)
    expect((await snapshot(b)).traits[0]!.value).toBeCloseTo(-0.1)
    expect((await project(a, toolMind, '')).character).toEqual([])
    expect((await project(a, mind, '')).character).toHaveLength(1)
    await changeMind(a, sample(1, -1), mind)
    expect((await snapshot(a)).revision).toBe(1)
    await changeMind(a, sample(1, -1, ['c']), mind)
    expect((await snapshot(a)).traits[0]!.value).toBeLessThan(t.value)
    const lock = { revision: 2, id: t.id, edit: 'lock', value: 0, summary: '' } as const
    await changeMind(a, lock, mind)
    await changeMind(a, sample(3, 1, ['d']), mind)
    expect((await snapshot(a)).revision).toBe(3)
    await expect(changeMind(a, lock, mind)).rejects.toThrow('刷新')
    await changeMind(a, { ...lock, revision: 3 }, mind)
    await changeMind(a, { ...lock, revision: 4, edit: 'reset' }, mind)
    const page = await snapshot(a, 0, t.id)
    expect(page.traits).toEqual([])
    expect(page.total).toBe(5)
    expect(page.history.at(-1)?.sources[0]).toMatchObject({ id: 'a', revision: 0 })
  })
})

dbTest('pages updates, shares evidence snapshots and rolls back a failed batch', async db => {
  const op = sample(0, 1)
  op.insights = Array.from({ length: 30 }, (_, i) => ({ ...op.insights[0]!, name: '特征' + i }))
  await changeMind(db, op, mind)
  expect((await db.query('SELECT count(*)::int AS n FROM personality.sources')).rows[0].n).toBe(2)
  expect((await db.query('SELECT count(*)::int AS n FROM personality.citations')).rows[0].n).toBe(60)
  expect((await project(db, mind, '特征29')).character).toHaveLength(12)
  const page = await snapshot(db, 12)
  expect(page.total).toBe(30)
  expect(page.history[0]?.after?.name).toBe('特征17')
  expect((await snapshot(db, 24)).history).toHaveLength(6)
  expect((await snapshot(db, 0, '', Date.now() + 10000)).total).toBe(0)
  await expect(transaction(db, async () => {
    await apply(db, { revision: 1, edit: 'clear', id: '', value: 0, summary: '' }, mind)
    throw Error('撤销事务')
  })).rejects.toThrow('撤销事务')
  expect(await snapshot(db, 12)).toEqual(expect.objectContaining({ total: 30, revision: 1 }))
  expect((await snapshot(db)).traits).toHaveLength(30)
})

dbTest('reuses reflection for all modules and only projects enabled information on the next turn', async (db, root) => {
  const all = { ...mind, values: true, relationship: true, awareness: true, mood: true }
  const op = sample(0, 1)
  const roles: string[] = []
  const state = botState(root, async operation => {
    if (operation.action === 'cognition') return project(db, all, operation.query)
    if (operation.action === 'reflect') return op.facts
    if (operation.action === 'learn') await changeMind(db, operation, all)
  })
  await state.review(async role => {
    roles.push(role)
    return JSON.stringify({ emotion: '好奇', refinements: [], insights:
      ['growth', 'values', 'relationship', 'awareness', 'strategy', 'preference'].map(kind =>
        ({ ...op.insights[0], kind, name: kind, summary: kind + '-summary' })) })
  }, false, () => {}, () => true, all)
  const active = await project(db, all, '')
  expect(active.character.map(t => t.kind)).toEqual(['growth', 'values', 'awareness'])
  expect(active.social.map(t => t.kind)).toEqual(['relationship', 'preference'])
  expect(active.strategy).toHaveLength(1)
  expect((await state.emotion()).emotion).toBe('好奇')
  expect(roles).toEqual(['understanding', 'decision', 'action'])
  const tool = await project(db, toolMind, '')
  expect(tool.character).toEqual([])
  expect(tool.social.map(t => t.kind)).toEqual(['preference'])
  expect(JSON.stringify(tool).length).toBeLessThan(JSON.stringify(active).length)
  expect(JSON.stringify(active)).not.toContain('经历 a')
})

dbTest('runs one three-stage reflection and ignores disabled mood, speech and merged duplicate evidence', async (db, root) => {
  const roles: string[] = [], actions: string[] = []
  const state = botState(root, async op => {
    actions.push(op.action)
    if (op.action === 'cognition') return project(db, mind, op.query)
    if (op.action === 'reflect') return sample(0, 1).facts
    if (op.action === 'learn') await changeMind(db, op, mind)
  })
  await state.review(async role => {
    roles.push(role)
    return JSON.stringify({ insights: sample(0, 1).insights, emotion: '好奇', message: '主动',
      refinements: [{ keepId: 'a', content: '经历 a', mergeIds: ['b'] }] })
  }, false, () => { throw Error('主动发言') }, () => true, mind)
  expect(roles).toEqual(['understanding', 'decision', 'action'])
  expect(actions).toEqual(['reflect', 'cognition', 'commit', 'learn'])
  expect((await snapshot(db)).traits).toEqual([])
  expect((await state.emotion()).emotion).toBe('平静')
  expect(mindOf({ ...botSettings('cognition'), mind: { ...mind, personality: false } }).growth).toBe(false)
})
