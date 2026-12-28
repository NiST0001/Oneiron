import { expect } from 'vitest'
import { dbTest, withCognition } from './cognition-db'
import { observe, peopleContext, peoplePage } from '../../../../src/main/bots/cognition/social-store'
import { mindOf, botSettings, toolMind, type PeopleUpdate } from '../../../../src/shared/bots'

dbTest('reevaluates directed attitudes with evidence and exposes historical snapshots only with the network', async db => {
  const owner = { name: '星' }, mind = { ...toolMind, people: true, network: true }
  const edge = { from: 'self', to: 'user', label: '朋友', status: 'confirmed' as const }
  await observe(db, owner, mind, { action: 'people', source: { turn: 'first' }, update: {
    people: [{ id: 'user', impression: '待了解' }], links: [{ ...edge, trust: '一般' }]
  } })
  const evidenceAt = Date.now() + 100
  await observe(db, owner, mind, { action: 'people', source: { extraction: 'later', evidenceAt }, update: {
    people: [{ id: 'user', impression: '守时', reassessment: '按时赴约' }],
    links: [{ ...edge, trust: '信赖', reassessment: '多次履约' }]
  } })
  await observe(db, owner, mind, { action: 'people', source: { memory: 'old', revision: 2, evidenceAt: evidenceAt - 50 }, update: {
    people: [{ id: 'user', impression: '迟到', reassessment: '旧经历' }],
    links: [{ ...edge, trust: '存疑', reassessment: '旧经历' }]
  } })
  const page = await peoplePage(db, owner, 'user')
  expect(page.people[1]).toMatchObject({ impression: '守时' })
  expect(page.links).toMatchObject([{ ...edge, trust: '信赖' }])
  expect(page.events.filter(e => e.ids.length === 2)).toMatchObject([
    { relation: { trust: '信赖' }, text: '多次履约' }, { relation: { trust: '一般' } }
  ])
  const hidden = await peoplePage(db, owner, 'user', 0, false)
  expect(hidden.links).toEqual([])
  expect(hidden.events.every(e => e.ids.length === 1)).toBe(true)
})

dbTest('saves wakeup tool impressions only for known recent channel peers without inventing interactions', async db => {
  const owner = { name: '星' }, mind = { ...toolMind, people: true, network: true }
  const id = 'channel:milky:1:42'
  await observe(db, owner, mind, { action: 'people', source: { turn: 'group', peers: [id] },
    update: { people: [{ id, name: '甲' }] } }, 100)
  const saved = await observe(db, owner, mind, { action: 'people', source: { turn: 'wake:x:tool:y', linkPeers: [id] },
    update: { people: [{ id, name: '改名', impression: '细心' }, { id: 'channel:milky:1:43', name: '乙' }] } }, 200)
  expect(saved.people).toEqual([id])
  expect((await peoplePage(db, owner, id)).people.at(-1)).toMatchObject({ id, name: '甲', impression: '细心', lastInteraction: 100 })
})

dbTest('keeps names, direction and evidence scoped to each bot and separates reported facts from reflection', async db => {
  const owner = { name: '呱呱', userName: '长乐' }
  const mind = { ...toolMind, people: true, network: true }
  const say = (turn: string, update: PeopleUpdate) => observe(db, owner, mind, { action: 'people', source: { turn }, update })
  await say('a', { people: [{ id: 'new', name: '未央', aliases: ['阿央'] }], links: [
    { from: 'self', to: 'new', label: '待介绍', status: 'proposed' }] })
  await say('a', { people: [{ id: 'new', name: '重复提交' }] })
  await say('b', { people: [{ id: 'friend', name: '阿央', identity: '同学' }, { id: 'distinct:2', name: '未央', identity: '邻居' }],
    links: [{ from: 'friend', to: 'self', label: '听说过', status: 'reported' }] })
  await observe(db, owner, mind, { action: 'people', source: { memory: 'm', revision: 1 }, update: {
    people: [{ id: 'p1', name: '改名', impression: '友善', met: true }],
    links: [{ from: 'self', to: 'p1', label: '好友', status: 'confirmed', feeling: '期待' }]
  } })
  const page = await peoplePage(db, owner, 'p1')
  expect(page.people.slice(2)).toMatchObject([{ name: '未央', identity: '同学', impression: '友善', met: false },
    { name: '未央', id: 'p2' }])
  expect((await peoplePage(db,owner,'p2')).people[3]).toMatchObject({ identity: '邻居' })
  expect(page.links).toMatchObject([{ status: 'proposed', feeling: '期待' }, { status: 'reported' }])
  expect(page.events[0]!.source).toMatchObject({ memory: 'm', revision: 1 })
  for (let i = 0; i < 21; i++) await say('event-' + i, { people: [{ id: 'p1', event: '经历 ' + i }] })
  const first = await peoplePage(db, owner, 'p1')
  expect(first.events).toHaveLength(20)
  expect(first.hasMore).toBe(true)
  const more = await peoplePage(db, owner, 'p1', first.events.length)
  expect(more.events[0]!.source).toMatchObject({ turn: 'event-0' })
  expect(more.hasMore).toBe(false)
  await withCognition(async other => { expect((await peoplePage(other, owner)).people).toHaveLength(2) })
  const off = mindOf({ ...botSettings('cognition'), mind: { ...mind, people: false } })
  expect(off.network).toBe(false)
  expect(await peopleContext(db, owner, off, '未央')).toEqual({})
  const partial = await peopleContext(db, owner, { ...mind, network: false }, '阿央')
  expect(partial.contacts?.links).toBeUndefined()
  expect(partial.contacts?.events.every(e => e.ids.length === 1)).toBe(true)
})
