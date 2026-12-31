import { expect, it, vi } from 'vitest'
import * as feelings from '../../../../src/main/bots/evolution/feelings'
import { recover } from '../../../../src/main/bots/evolution/rhythm'
import { absorb, contact, perspective, responses, withheld } from '../../../../src/main/bots/thinking/psyche'

const author = { person: 'qq:41', room: 'g', seq: 3, replyId: 'r', at: 2 }
const peer = { ...author, person: 'qq:42', seq: 4, replyId: 's' }
const mirror = { image: '分享时可能太急', adjustment: '先听听对方的打算' }

it('keeps a tentative self-image with the real speaker and room even when learning identities coincide', () => {
  const state = { ...recover(), myQQ: ['qq:41', 'qq:42'] }
  const input = { seq: 3, mirror }
  const next = absorb(state, 'chat', input, [peer, author])
  const [own, other, elsewhere] = perspective(next, [author, peer, { ...author, room: 'h' }])
  expect(own?.mirror).toMatchObject(mirror)
  expect(other?.mirror).toBeUndefined()
  expect(elsewhere?.mirror).toBeUndefined()
  expect(perspective(next, [author], { social: false })[0]?.mirror).toBeUndefined()
  expect(absorb(state, 'chat', input, [author], undefined, undefined, { social: false }).mirrors).toBeUndefined()
  expect(absorb(state, 'chat', { mirror }, [peer, author]).mirrors).toBeUndefined()
  expect(absorb(next, 'chat', { mirror: { ...mirror, image: '重复来信' } }, [author]).mirrors).toEqual(next.mirrors)
})

it('settles a forecast once per actual responder and carries the surprise into later choices', () => {
  const add = vi.spyOn(feelings, 'addFeeling')
  try {
    const state = recover()
    contact(state, { id: 'sent', room: 'g', at: 1, text: '私密内容' }, { expected: '欢迎' })
    const feedback = { id: 'sent', signal: '主动延续' }
    const input = { reactions: [{ ...feedback, seq: 3 }, { id: 'sent', signal: '拒绝', seq: 4 }] }
    const elsewhere = { ...author, room: 'h' }
    expect(absorb(state, 'chat', { feedback }, [elsewhere]).responses).toBeUndefined()
    const plain = absorb(state, 'chat', { feedback }, [author], undefined, undefined, { social: false })
    expect(plain.responses?.[0]?.score).toBe(0.45)
    const pending = { cost: 0, experience: undefined }
    const received = absorb(state, 'chat', { feedback, listening: true, exchange: '被理解' },
      [author], undefined, undefined, { pending, social: false })
    expect(received.affect.tolerance).toBeCloseTo(75.85)
    expect(pending.experience).toBeUndefined()
    expect(received.lastContact).toBeUndefined()
    expect(plain.responses?.[0]?.comparison).toBeUndefined()
    expect(add).not.toHaveBeenCalled()
    const next = absorb(state, 'chat', input, [author, peer])
    expect(add.mock.calls.map(call => call[1])).toMatchObject([{ emotion: '惊喜', intensity: 25 }, { emotion: '失落', intensity: 75 }])
    expect(JSON.stringify(add.mock.calls.map(call => call[1]))).not.toContain('私密内容')
    expect(perspective(next, [author, peer, elsewhere]).map(row => row.comparison?.gap)).toEqual([0.25, -0.75, undefined])
    expect(next.responses?.find(row => row.person === author.person)?.score).toBeGreaterThan(0.45)
    expect(withheld(responses(next), peer.person)).toBe(true)
    absorb(next, 'chat', input, [author, peer])
    absorb(state, 'chat', input, [author, peer], undefined, undefined, { mood: false })
    expect(add).toHaveBeenCalledTimes(2)
  } finally {
    add.mockRestore()
  }
})
