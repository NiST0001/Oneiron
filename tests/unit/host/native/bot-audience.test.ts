import { expect, it } from 'vitest'
import { audience, sentReceipt } from '../../../../src/main/bots/cognition/audience'
import { channelPersonId, channelTopic } from '../../../../src/main/bots/channels/identity'
import type { GroupTurn, Message } from '../../../../src/main/bots/groups'

const member = { botId: 'me', name: 'A', duty: '' }
const group = { id: 'g', name: 'room', members: [member], mode: 'mention' as const, announcement: '', host: 'me' }
const row = (seq: number, extra?: Partial<Message>): Message =>
  ({ seq, time: seq * 100, botId: null, name: 'same', notice: 0, text: '', ...extra })
const base: GroupTurn = { id: 'run', group, member, phase: 'direct', messages: [row(1)] }

it('keeps the current internal topic and actual receipt, excluding self and in-turn images', () => {
  expect(audience(undefined)).toEqual([{ person: 'user', replyId: '' }])
  const messages = [row(1), row(2), row(3, { botId: 'me' }), row(4, { botId: 'other' })]
  expect(audience({ ...base, messages })).toEqual([
    { person: 'user', room: 'g', seq: 2, replyId: 'group:g:2', at: 200 },
    { person: 'bot:other', room: 'g', seq: 4, replyId: 'group:g:4', at: 400 }
  ])
  const request = { operation: 'send' as const, groupId: 'g', images: ['/private/photo.png'] }
  const receipt = { groupId: 'g', seq: 8 }
  expect(sentReceipt({ action: 'group', request }, receipt, undefined, 9)).toEqual({ id: 'group:g:8', room: 'g', text: '[图片]', at: 9 })
  expect(sentReceipt({ action: 'group', request, turnId: 'run' }, receipt)).toBeUndefined()
  expect(sentReceipt({ action: 'group', request }, { error: 'busy' })).toBeUndefined()
})

it('matches the visible batch and updates to the actual room, retaining each sender and sequence', () => {
  const account = { provider: 'milky', appId: '100' }
  const target = { kind: 'group' as const, conversation: '900', sender: '41' }
  const room = channelTopic(account, target)
  const personId = channelPersonId(account, target)
  const turn = { ...base, externalChannel: true, group: { ...group, id: room }, channelRoom: { ...account, room: '900' },
    messages: [row(2, { personId }), row(4, { personId })], channelBatch: [4, 6, 8],
    reading: { mentions: [], waitedSeconds: 1, updates: [row(6, { personId }),
      row(8, { personId: channelPersonId(account, { ...target, sender: '42' }) }), row(10, { personId })] } }
  const speakers = audience(turn, '41，42')
  expect(speakers.map(s => [s.person, s.seq])).toEqual([['qq:41', 4], ['qq:41', 6], ['qq:42', 8]])
  expect(audience(turn, '41').map(s => s.person)).toEqual(['user', 'user', 'qq:42'])
  const request = { ...account, operation: 'send' as const, kind: 'group' as const, provider: 'milky' as const, id: '900', text: 'hi' }
  const receipt = sentReceipt({ action: 'napcat', request }, { messageId: 'a' })!
  expect(speakers.every(s => s.room === receipt.room && s.replyId === `group:${room}:${s.seq}`)).toBe(true)
  expect(sentReceipt({ action: 'napcat', request }, { error: 'offline' })).toBeUndefined()
})

it('shares QQ numbers across bridges, scopes official OpenIDs and preserves distinct private send IDs', () => {
  const request = { operation: 'send' as const, kind: 'user' as const, appId: '100', id: '41', file: '/private/photo.png', media: 'image' as const }
  const result = { messageId: 'msg' }
  const sent = sentReceipt({ action: 'napcat', request }, result)!
  const other = sentReceipt({ action: 'napcat', request: { ...request, provider: 'onebot11', appId: '200' } }, result)!
  expect(sent.person).toBe('qq:41')
  expect(other.person).toBe(sent.person)
  expect(other.id).not.toBe(sent.id)
  expect(sent.text).toBe('[image]')
  expect(sentReceipt({ action: 'napcat', request }, result, '41')?.person).toBe('user')
  const direct = 'channel:qq:100:direct:41'
  const turn = { ...base, externalChannel: true, messages: [row(1, { personId: direct })] }
  expect(audience(turn, '41')[0]?.person).toBe(direct)
  expect(audience(turn, direct)[0]?.person).toBe('user')
  expect(audience({ ...turn, messages: [row(1, { personId: 'channel:qq:100:group:900:41' })] }, direct)[0]?.person)
    .toBe('channel:qq:100:group:900:41')
})
