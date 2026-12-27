import { expect } from 'vitest'
import { dbTest, withCognition } from './cognition-db'
import { observe, peopleContext, peoplePage } from '../../../../src/main/bots/cognition/social-store'
import { mindOf, botSettings, toolMind, type PeopleUpdate } from '../../../../src/shared/bots'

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
