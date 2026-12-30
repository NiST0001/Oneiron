import type { Account, IncomingText } from './adapter'
import { storageProvider, isChannelBridge } from '../../../shared/desktop-protocol/bot-channels'

export function ownerBatch(owners: string | undefined, account: Account, input: { message: IncomingText }[]) {
  if (!owners || !input.length) return false
  const ids = new Set(owners.split(/[\s,，;；、]+/).filter(Boolean))
  return input.every(({ message }) => {
    if (account.provider === 'qq') return ids.has(channelPersonId(account, message))
    return isChannelBridge(account.provider) && /^[1-9]\d*$/.test(message.sender) && ids.has(message.sender)
  })
}

export function channelTopic(account: Pick<Account, 'provider' | 'appId'>,
  message: Pick<IncomingText, 'kind' | 'conversation' | 'sender'>) {
  return JSON.stringify([storageProvider(account.provider), account.appId, message.kind, message.conversation,
    ...(message.kind === 'group' ? [] : [message.sender])])
}

// QQ Bot exposes room-scoped member OpenIDs and separate direct OpenIDs.
// The bridges expose the same account ID in private chats and across groups.
export function channelPersonId(account: Pick<Account, 'provider' | 'appId'>,
  message: Pick<IncomingText, 'kind' | 'conversation' | 'sender'>): string {
  const scope = account.provider !== 'qq' ? [] : message.kind === 'group' ? ['group', message.conversation] : ['direct']
  return 'channel:' + [storageProvider(account.provider), account.appId, ...scope, message.sender].map(encodeURIComponent).join(':')
}
