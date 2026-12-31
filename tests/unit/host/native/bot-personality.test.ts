import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect } from 'vitest'
import { withCognition, dbTest } from './cognition-db'
import { transaction } from '../../../../src/main/postgres/runtime'
import { botSettings, mindOf, toolMind, type Bot, type BotOperation } from '../../../../src/shared/bots'
import { changeMind as apply, project, snapshot } from '../../../../src/main/bots/cognition/personality-store'
import { botState } from '../../../../src/main/bots/evolution/reflection'
import { runGroupTurn } from '../../../../src/main/bots/groups/runtime'
import { observe, peopleContext, peoplePage, userAccounts } from '../../../../src/main/bots/cognition/social-store'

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
    expect(page.growthScores).toEqual({})
    expect(page.total).toBe(5)
    expect(page.history.at(-1)?.sources[0]).toMatchObject({ id: 'a', revision: 0 })
  })
})

dbTest('ranks traits by recalled evidence even when a different name occurs verbatim', async db => {
  const op = sample(0, 1)
  op.insights.push({ ...op.insights[0]!, name: '观察夜空', sourceIds: ['c', 'd'] })
  op.facts.push(...sample(0, 1, ['c','d']).facts)
  await changeMind(db, op, mind)
  expect((await project(db, mind, '探索', ['c'])).character[0]?.name).toBe('观察夜空')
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
  const quality = page.traits.reduce((sum, t) => sum + 0.6 * t.confidence + 0.4 * t.stability, 0) / 30
  // All 30 traits cite the same two memories, even across history pages.
  expect(page.growthScores.growth).toBeCloseTo(quality * Math.sqrt(30 / 33 * 2 / 10))
  const filtered = await snapshot(db, 0, page.traits[0]!.id, Date.now() + 10000)
  expect(filtered.growthScores.growth).toBeCloseTo(page.growthScores.growth!)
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
  }, () => 0.5)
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

dbTest('moves old account links into the user profile without exposing them through contacts', async (db, root) => {
  const path = join(root, 'reflection.json')
  await writeFile(path, JSON.stringify({ recent: [], rhythm: {
    interests: [], fatigue: 15, at: Date.now(), myQQ: ['qq:12345']
  } }))
  const owner = { name: '星' }, enabled = { ...mind, people: true }
  const open = () => botState(root, async op => {
    if (op.action === 'cognition') return { accounts: await userAccounts(db) }
    if (op.action === 'user.accounts') return userAccounts(db, op.accounts)
  })
  const state = open()
  await state.context('')
  await state.observe('tool')
  const { rhythm } = JSON.parse(await readFile(path, 'utf8'))
  expect(rhythm.myQQ).toBeUndefined()
  expect(rhythm.fatigue).toBeUndefined()
  expect(rhythm.affect.fatigue).toBeCloseTo(15, 1)
  await observe(db, owner, enabled, { action: 'people', source: { turn: '1' },
    update: { people: [{id: 'user', impression: '细心'}] } })
  expect(JSON.stringify(await peopleContext(db, owner, enabled, ''))).not.toContain('12345')
  const again = open()
  await again.context('')
  const view = () => again.outlook([[{ person: 'qq:12345', room: 'r', replyId: '1' }]])
  expect((await view()).windows[0]?.speakers[0]?.knownAs).toBe('user')
  await again.observe('chat', { myQQ: { remove: ['12345'] } }, [], [], undefined, '12345 已停用')
  expect(await userAccounts(db)).toEqual([])
  expect((await view()).windows[0]?.speakers[0]?.knownAs).toBe('qq:12345')
})

dbTest('discovers people and links from cited memories without replacing newer observations', async (db, root) => {
  const owner = { name: '星' }, enabled = { ...mind, people: true, network: true }
  await observe(db, owner, enabled, { action: 'people', source: { turn: 'now' }, update: {
    people: [{ id: 'a', name: '青', identity: '导师', impression: '认真' }],
    links: [{ from: 'self', to: 'a', label: '同事', status: 'confirmed', trust: '信任' }]
  } })
  const state = botState(root, async op => {
    if (op.action === 'reflect') return [{ id: 'm', revision: 2, content: '青说小白是她的同学' }]
    if (op.action === 'cognition') return project(db, enabled, op.query)
    if (op.action === 'people') await observe(db, owner, enabled, op)
  }, () => 0.5)
  await state.review(async () => JSON.stringify({ contacts: [
    { memoryId: 'unknown', people: [{ id: 'x', name: '未引用' }] },
    { memoryId: 'm', people: [{ id: 'p1', identity: '学生', impression: '旧印象' }, { id: 'b', name: '小白' }],
      links: [{ from: 'p1', to: 'b', label: '同学', status: 'reported' },
        { from: 'self', to: 'p1', label: '陌生人', status: 'ended', trust: '未知' }] }
  ] }), false, () => {}, () => true, enabled)
  const page = await peoplePage(db, owner, 'p1')
  expect(page.people.slice(2)).toMatchObject([{ identity: '导师', impression: '认真' }, { id: 'p2', name: '小白' }])
  expect(page.links).toMatchObject([{ label: '同事', status: 'confirmed', trust: '信任' }, { from: 'p1', to: 'p2', label: '同学' }])
  expect(page.events[0]?.source).toEqual({ memory: 'm', revision: 2 })
})

dbTest('reuses a cited bot ID through reflection, direct interaction and extraction', async (db, root) => {
  const owner = { name: '星' }, enabled = { ...mind, people: true, network: true }
  const id = 'bot:member-123'
  const state = botState(root, async op => {
    if (op.action === 'reflect') return [{ id: 'm', revision: 1, content: `青 [${id}] 参与了编剧` }]
    if (op.action === 'cognition') return project(db, enabled, op.query)
    if (op.action === 'people') await observe(db, owner, enabled, op)
  }, () => 0.5)
  await state.review(async () => JSON.stringify({ contacts: { memoryId: 'm', peers: ['bot:member'],
    people: [{ id, name: '青', identity: '编剧' }, { id: 'bot:member', name: '错引' }] } }), false, () => {}, () => true, enabled)
  await observe(db, owner, enabled, { action: 'people', source: { turn: 'g', peers: [id] },
    update: { people: [{ id, name: '青', impression: '认真' }] } })
  await observe(db, owner, enabled, { action: 'people', source: { extraction: 'g', peers: [id] },
    update: { links: [{ from: 'self', to: id, label: '合作', status: 'confirmed' }] } })
  const page = await peoplePage(db, owner, id)
  expect(page.people.slice(2)).toMatchObject([{ id, identity: '编剧', impression: '认真' }])
  expect(page.links).toMatchObject([{ to: id }])
})

dbTest('allows existing profile edits without granting cross-room interactions or extra link endpoints', async db => {
  const owner = { name: '星' }, enabled = { ...mind, people: true, network: true }
  const current = 'channel:qq:1:direct:1', prior = 'channel:qq:1:group:2:2', hidden = 'bot:other'
  await observe(db, owner, enabled, { action: 'people', source: { turn: 'earlier', peers: [prior, hidden] },
    update: { people: [{ id: prior, name: '青' }, { id: hidden, name: '白' }] } })
  const member = { botId: 'me', name: '星', duty: '' }
  const settings = botSettings('cognition')
  settings.mind = enabled
  const before = (await peoplePage(db, owner, prior)).people.find(p => p.id === prior)!
  const contacts = { linkPeers: [hidden], people: [{ id: current }, { id: prior, name: '小青' },
    { id: 'temp', name: '白', impression: '错认' }], links: [prior, hidden].map(to => ({ from: current, to, label: '同事', status: 'reported' as const })) }
  const result = await runGroupTurn({ id: 't', phase: 'direct', member, externalChannel: true,
    group: { id: 'g', name: '私聊', mode: 'free', rounds: 1, announcement: '', host: 'me', members: [member] },
    messages: [{ seq: 1, time: 2, botId: null, name: '甲', text: hidden, personId: current, notice: 0 }] },
  { settings } as Bot, new AbortController().signal, {
    history: async () => [{ id: prior, name: '青', text: hidden, time: 1 }],
    prepare: async () => ({ details: {}, contacts }), respond: async () => '好',
    call: async op => { if (op.action === 'people') await observe(db, owner, enabled, op) },
    remember: async entries => { expect(entries[0]).toMatchObject({ peers: [current], linkPeers: [prior] }) }
  })
  expect(result.warning).toBe('')
  expect((await peoplePage(db, owner, current)).links).toMatchObject([{ from: current, to: prior }])
  const updated = (await peoplePage(db, owner, prior)).people.find(p => p.id === prior)!
  expect(updated).toMatchObject({ name: '小青', aliases: ['青'] })
  expect('lastInteraction' in updated && updated.lastInteraction).toBe('lastInteraction' in before && before.lastInteraction)
  expect((await peoplePage(db, owner, hidden)).events).toHaveLength(1)
})

dbTest('keys external peers by source ID and deduplicates extraction independently of peer order', async db => {
  const owner = { name: '星', userName: '小白' }, enabled = { ...mind, people: true, network: true }
  const a = 'channel:qq:1:direct:12', b = a + '3'
  for (const peers of [[a,b], [b,a]]) await observe(db, owner, enabled, { action: 'people', source: { extraction: 'batch', peers },
    update: { people: [{ id: a, name: '小白' }, { id: b, name: '小白' }, { id: 'user', impression: '渠道发言者' }],
      links: [{ from: a, to: b, label: '朋友', status: 'reported' }, { from: 'user', to: b, label: '朋友', status: 'reported' }] } })
  const page = await peoplePage(db, owner, 'user')
  expect(page.people.map(p => p.id)).toEqual(['self','user',a,b])
  expect(page.events).toHaveLength(1)
  expect(page.people[1]).not.toHaveProperty('lastInteraction')
  expect(page.links).toEqual([])
  expect((await peoplePage(db, owner, a)).events).toHaveLength(2)
  for (let i = 0; i < 5; i++) await observe(db, owner, enabled, { action: 'people', source: { turn: String(i) },
    update: { people: [{ id: 'other', name: '路人' + i }] } })
  expect((await peopleContext(db, owner, enabled, `【${a}】`)).contacts?.links).toMatchObject([{ from: a, to: b }])
})

dbTest('edits known profiles across chats while keeping link and interaction attribution', async db => {
  const owner = { name: '星' }, enabled = { ...mind, people: true, network: true }
  const a = 'channel:qq:1:direct:12', b = 'channel:milky:2:12'
  await observe(db, owner, enabled, { action: 'people', source: { turn: 'a', peers: [a] },
    update: { people: [{ id: a, name: '青' }] } })
  const before = await peoplePage(db, owner, a)
  for (const source of [{ turn: 'b', peers: [b] }, { extraction: 'b', peers: [b] }, { turn: 'local' }]) {
    await observe(db, owner, enabled, { action: 'people', source, update: {
      people: [{ id: a, name: '小青', identity: '同事' }],
      links: [{ from: 'self', to: a, label: '朋友', status: 'confirmed' }]
    } })
  }
  const after = await peoplePage(db, owner, a)
  expect(after.people.at(-1)).toMatchObject({ name: '小青', identity: '同事' })
  expect(after.links).toEqual(before.links)
  expect(after.people.at(-1)).toMatchObject({ lastInteraction: (before.people.at(-1) as { lastInteraction: number }).lastInteraction })
})

dbTest('combines discoveries for one memory and derives its channel peers from that fact alone', async (db, root) => {
  const owner = { name: '星' }, enabled = { ...mind, people: true, network: true }
  const a = 'channel:qq:1:group:2:123', b = 'channel:milky:2:12'
  const state = botState(root, async op => {
    if (op.action === 'reflect') return [{ id: 'm', revision: 3, content: `[${a}] 提到同事青` },
      { id: 'other', revision: 1, content: `[${b}] 打招呼` }]
    if (op.action === 'cognition') return project(db, enabled, op.query)
    if (op.action === 'people') await observe(db, owner, enabled, op)
  }, () => 0.5)
  await state.review(async () => JSON.stringify({ contacts: [
    { memoryId: 'm', peers: [b], people: [{ id: a, name: '白' }, { id: b, name: '错引' },
      { id: a.slice(0,-1), name: '前缀' }, { id: 'user', impression: '错认' }] },
    { memoryId: 'm', people: [{ id: 'x', name: '青' }], links: [{ from: a, to: 'x', label: '同事', status: 'reported' }] }
  ] }), false, () => {}, () => true, enabled)
  const page = await peoplePage(db, owner, a)
  expect(page.people.map(p => p.id)).toEqual(['self', 'user', 'p1', a])
  expect(page.links).toMatchObject([{ from: a, to: 'p1', label: '同事' }])
  expect(page.events.map(e => e.source)).toEqual(Array(2).fill({ memory: 'm', revision: 3 }))
  expect((await peoplePage(db, owner, 'user')).events).toHaveLength(1)
})

dbTest('runs one three-stage reflection and ignores disabled mood, speech and merged duplicate evidence', async (db, root) => {
  const roles: string[] = [], actions: string[] = []
  const state = botState(root, async op => {
    actions.push(op.action)
    if (op.action === 'cognition') return project(db, mind, op.query)
    if (op.action === 'reflect') return sample(0, 1).facts
    if (op.action === 'learn') await changeMind(db, op, mind)
  }, () => 0.5)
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
