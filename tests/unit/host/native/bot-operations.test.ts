import { expect, it } from 'vitest'
import { createBotsDomain } from '../../../../src/host/native/business/bots'
import { registerNativeBusinessDomains } from '../../../../src/host/native/business/registry'
import { BotCollection } from '../../../../src/main/bots/collection'
import { BOT_OPERATIONS } from '../../../../src/shared/desktop-protocol/bot-operations'
import { parseNativeBusinessRequest } from '../../../../src/shared/desktop-protocol/native-business'

it('registers every shared bots operation as a valid native request', () => {
  const domain = createBotsDomain(new BotCollection('', ''), { filterModels: async models => models },
    async () => [], async () => [], async () => [])
  const registered = registerNativeBusinessDomains([domain]).get('bots')!.operations
  expect(registered).toEqual(new Set(BOT_OPERATIONS))
  expect(BOT_OPERATIONS).toEqual(expect.arrayContaining(['mind.edit', 'group.retry', 'group.relations', 'group.seen']))
  for (const operation of registered) {
    const request = { domain: 'bots', operation, target: null, args: {}, intentRevision: 1 }
    expect(parseNativeBusinessRequest(JSON.stringify(request))).toEqual(request)
  }
})
