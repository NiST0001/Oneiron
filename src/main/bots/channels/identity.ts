import type { Account, IncomingText } from './adapter'

export function channelTopic(account: Pick<Account, 'provider' | 'appId'>,
  message: Pick<IncomingText, 'kind' | 'conversation' | 'sender'>) {
  return JSON.stringify([account.provider, account.appId, message.kind, message.conversation,
    ...(message.kind === 'group' ? [] : [message.sender])])
}

// QQ Bot exposes room-scoped member OpenIDs and separate direct OpenIDs.
// The bridges expose the same QQ number in private chats and across groups.
export function channelPersonId(account: Pick<Account, 'provider' | 'appId'>,
  message: Pick<IncomingText, 'kind' | 'conversation' | 'sender'>): string {
  const scope = account.provider !== 'qq' ? [] : message.kind === 'group' ? ['group', message.conversation] : ['direct']
  return 'channel:' + [account.provider, account.appId, ...scope, message.sender].map(encodeURIComponent).join(':')
}
