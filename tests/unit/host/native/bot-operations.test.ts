import { expect, it } from 'vitest'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { nativeBusinessLane, registerNativeBusinessDomains } from '../../../../src/host/native/business/registry'
import { editSettings, groupSettings, settingsSnapshot } from '../../../../src/main/bots/channels/settings'
import type { Account } from '../../../../src/main/bots/channels/adapter'
import { BotCollection } from '../../../../src/main/bots/collection'
import { BOT_OPERATIONS } from '../../../../src/shared/desktop-protocol/bot-operations'
import { parseNativeBusinessRequest } from '../../../../src/shared/desktop-protocol/native-business'

it('registers every shared bots operation as a valid native request', () => {
  const domain = createBotsDomain(new BotCollection('', ''), { filterModels: async models => models },
    async () => [], async () => [], async () => [])
  const registered = registerNativeBusinessDomains([domain]).get('bots')!.operations
  expect(registered).toEqual(new Set(BOT_OPERATIONS))
  expect(BOT_OPERATIONS).toEqual(expect.arrayContaining(['mind.edit', 'group.retry', 'group.relations', 'group.seen', 'channel.settings', 'channel.connection']))
  expect(nativeBusinessLane('bots', 'channel.settings', null)).toBe('bots')
  for (const operation of registered) {
    const request = { domain: 'bots', operation, target: null, args: {}, intentRevision: 1 }
    expect(parseNativeBusinessRequest(JSON.stringify(request))).toEqual(request)
  }
})

it('inherits account settings and only stores distinct room fields', () => {
  const legacy: Partial<Account> = { groupMode: 'auto' }
  const account = editSettings(legacy, '', { audio: false, limit: 50 })
  expect(groupSettings(account)).toEqual({ mode: 'auto', limit: 50, minutes: 30, tokens: 8192, mergeSeconds: 5,
    mentionSeconds: 2, cooldownSeconds: 0, images: true, audio: false, proactiveRead: true })
  const room = editSettings(account, '123', { mode: 'read', audio: false, limit: 25 })
  expect(room.rooms).toEqual({ '123': { mode: 'read', limit: 25 } })
  const changed = editSettings(room, '', { audio: true, limit: 25, mode: 'silent' })
  expect(changed.groupMode).toBe('silent')
  expect(changed.rooms).toEqual({ '123': { mode: 'read' } })
  expect(groupSettings(changed, '123')).toMatchObject({ audio: true, mode: 'read', limit: 25 })
  expect(groupSettings(changed, '456').mode).toBe('silent')
  expect(editSettings(changed, '123', null).rooms).toBeUndefined()
  const reset = editSettings(changed, '', null)
  expect(groupSettings(reset)).toEqual(groupSettings({}))
  expect(groupSettings(reset, '123').mode).toBe('read')
  expect(groupSettings(legacy).mode).toBe('auto')
})

it('inherits independent minimum waits and cooldown, including explicit zero', () => {
  expect(() => editSettings({}, '', { limit: -1 })).toThrow()
  expect(() => editSettings({}, '123', { mergeSeconds: -1 })).toThrow(/非负整数/)
  expect(() => editSettings({}, '', { mentionSeconds: 1.5 })).toThrow(/非负整数/)
  expect(() => editSettings({}, '', { cooldownSeconds: -1 })).toThrow(/非负整数/)
  const account = editSettings<Partial<Account>>({}, '', { mergeSeconds: 15, mentionSeconds: 6, cooldownSeconds: 10 })
  const room = editSettings(account, '123', { mentionSeconds: 0, cooldownSeconds: 10 })
  expect(room.rooms).toEqual({ '123': { mentionSeconds: 0 } })
  expect(groupSettings(room, '123')).toMatchObject({ mergeSeconds: 15, mentionSeconds: 0, cooldownSeconds: 10 })
  expect(groupSettings(editSettings(room, '', null), '123')).toMatchObject({ mergeSeconds: 5, mentionSeconds: 0, cooldownSeconds: 0 })
})

it('ignores retired timing fields in saved account and room settings', () => {
  const legacy = { maxSeconds: 1, mentionMaxSeconds: 1, supplementSeconds: 3, recheck: false }
  const saved = { settings: { ...legacy, mergeSeconds: 9 }, rooms: { '123': { ...legacy, mentionSeconds: 4 } } }
  expect(groupSettings(saved)).toEqual({ ...groupSettings({}), mergeSeconds: 9 })
  expect(groupSettings(saved, '123')).toEqual({ ...groupSettings({}), mergeSeconds: 9, mentionSeconds: 4 })
  const retired: Partial<Account> = { ...saved, rooms: { '456': legacy as Account['settings'] & typeof legacy } }
  expect(settingsSnapshot(retired).rooms).toBeUndefined()
  const rooms = { ...retired.rooms, ...saved.rooms, '789': { ...legacy, mentionSeconds: 0 }, '999': { mergeSeconds: 9 } }
  expect(settingsSnapshot({ ...saved, rooms }).rooms).toEqual({
    '123': groupSettings(saved, '123'), '789': { ...groupSettings(saved), mentionSeconds: 0 }
  })
  const updated = editSettings(saved, '', { audio: false })
  expect(updated.settings).toEqual({ mergeSeconds: 9, audio: false })
  expect(updated.rooms).toEqual({ '123': { mentionSeconds: 4 } })
})
