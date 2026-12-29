import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { botState, thoughtStatus } from '../../../../src/main/bots/evolution/reflection'

it('links an alias to a lasting interest and resolves each conversation and speaker independently', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-topic-links-'))
  try {
    const state = botState(root, async () => undefined)
    const interest = '天体观测'
    const topic = '观星'
    const direct = { person: 'user' }
    const group = { person: 'user', room: 'club' }
    const member = { person: 'bot:moon', room: 'club' }
    for (const replyId of ['first', 'second']) {
      await state.observe('chat', { interest }, [{ ...direct, replyId }])
    }
    expect((await thoughtStatus(root)).interests).toMatchObject([{ topic: interest }])

    const motive = { kind: '跟进' as const, topic }
    await state.observe('chat', { motive: { ...motive, sameAs: interest } }, [{ ...direct, replyId: 'third' }])
    expect((await thoughtStatus(root)).urges).toMatchObject([{ topic: interest, ...direct }])
    await state.observe('chat', { motive }, [{ ...direct, replyId: 'fourth' }])
    expect((await thoughtStatus(root)).urges).toMatchObject([{ topic: interest, ...direct }])

    await state.observe('chat', { motive }, [{ ...group, replyId: 'club:1' }])
    await state.observe('chat', { motive }, [{ ...member, replyId: 'club:2' }])
    const expectScopes = async (...scopes: { person: string; room?: string }[]) => {
      const { urges } = await thoughtStatus(root)
      const visible = urges.map(({ topic, person, room }) => ({ topic, person, room }))
      expect(visible).toHaveLength(scopes.length)
      for (const { person, room } of scopes) expect(visible).toContainEqual({ topic: interest, person, room })
    }
    await expectScopes(direct, group, member)

    const resolved = { motive: { ...motive, resolved: true } }
    await state.observe('chat', resolved, [{ ...group, replyId: 'club:3' }])
    await expectScopes(direct, member)
    await state.observe('chat', resolved, [{ ...member, replyId: 'club:4' }])
    await expectScopes(direct)
    await state.observe('chat', resolved, [{ ...direct, replyId: 'fifth' }])
    expect(await thoughtStatus(root)).toMatchObject({ urges: [], interests: [{ topic: interest }] })
  } finally { await rm(root, { recursive: true, force: true }) }
})
