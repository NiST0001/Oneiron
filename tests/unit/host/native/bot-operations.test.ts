import { expect, it } from 'vitest'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { nativeBusinessLane, registerNativeBusinessDomains } from '../../../../src/host/native/business/registry'
import { editSettings, groupSettings } from '../../../../src/main/bots/channels/settings'
import type { Account } from '../../../../src/main/bots/channels/adapter'
import { BotCollection } from '../../../../src/main/bots/collection'
import { BOT_OPERATIONS } from '../../../../src/shared/desktop-protocol/bot-operations'
import { parseNativeBusinessRequest } from '../../../../src/shared/desktop-protocol/native-business'

it('registers every shared bots operation as a valid native request', () => {
  const domain = createBotsDomain(new BotCollection('', ''), { filterModels: async models => models },
    async () => [], async () => [], async () => [])
  const registered = registerNativeBusinessDomains([domain]).get('bots')!.operations
  expect(registered).toEqual(new Set(BOT_OPERATIONS))
  expect(BOT_OPERATIONS).toEqual(expect.arrayContaining(['mind.edit', 'group.retry', 'group.relations', 'group.seen', 'channel.settings']))
  expect(nativeBusinessLane('bots', 'channel.settings', null)).toBe('bots')
  for (const operation of registered) {
    const request = { domain: 'bots', operation, target: null, args: {}, intentRevision: 1 }
    expect(parseNativeBusinessRequest(JSON.stringify(request))).toEqual(request)
  }
})

it('inherits account settings and only stores distinct room fields', () => {
  const legacy: Partial<Account> = { groupMode: 'auto' }
  const account = editSettings(legacy, '', { audio: false, limit: 50 })
  expect(groupSettings(account)).toEqual({ mode: 'auto', limit: 50, minutes: 30, tokens: 8192, mergeSeconds: 3,
    maxSeconds: 10, cooldownSeconds: 0, images: true, audio: false, proactiveRead: true })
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

it('checks group timings against inherited values and accepts disabled merging', () => {
  expect(() => editSettings({}, '123', { maxSeconds: 2 })).toThrow(/最长等待/)
  expect(() => editSettings({}, '', { limit: -1 })).toThrow()
  expect(groupSettings(editSettings({}, '123', { mergeSeconds: 0 }), '123').mergeSeconds).toBe(0)
  const account = editSettings({}, '', { maxSeconds: 60 })
  const room = editSettings(account, '123', { mergeSeconds: 15 })
  expect(groupSettings(editSettings(room, '', null), '123')).toMatchObject({ mergeSeconds: 15, maxSeconds: 15 })
})
