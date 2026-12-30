import { storageProvider } from '../../../shared/desktop-protocol/bot-channels'
import type { Account, AdapterFactory, IncomingText, Peer } from './adapter'
import { SatoriAdapter } from './satori'
import { MilkyAdapter } from './milky'
import { OneBotAdapter } from './onebot'
import { OneBot11Adapter } from './onebot11'
import { QQAdapter } from './qq'

export const adapters: Record<string, AdapterFactory> = {
  qq: account => new QQAdapter(account),
  onebot11: account => new OneBot11Adapter(account),
  onebot12: account => new OneBotAdapter(account),
  satori: account => new SatoriAdapter(account),
  milky: account => new MilkyAdapter(account)
}
export type Binding = Omit<Account, 'secret'> & { ref?: string; secret?: string; detached?: boolean; disconnectedBy?: 'user' | 'agent' }
export type ChannelKey = Pick<Account, 'botId' | 'provider' | 'appId'>
export const accountId = (a: ChannelKey) => JSON.stringify([a.botId, storageProvider(a.provider), a.appId])
export const variable = (a: ChannelKey) => `ONEIRON_${a.provider.toUpperCase()}_SECRET_${a.appId}`
export const samePeer = (a: Peer, b: Peer) => a.kind === b.kind && a.id === b.id
export const permitted = (a: Binding, m: IncomingText) => !a.blocked?.some(peer => peer.kind === 'user'
  ? peer.id === m.sender : m.kind === 'group' && peer.id === m.conversation)

export function editPeer(binding: Binding, change: Peer & ({ enabled: boolean } | { name: string })): Binding {
  const { kind } = change, id = change.id.trim()
  if (!id || !['user', 'group'].includes(kind)) throw new Error('请选择用户或群')
  if ('enabled' in change) {
    const blocked = (binding.blocked ?? []).filter(p => !samePeer(p, { kind, id }))
    if (change.enabled) blocked.push({ kind, id })
    return { ...binding, blocked }
  }
  const aliases = { ...binding.aliases }, key = `${kind}:${id}`
  if (change.name.trim()) aliases[key] = change.name.trim()
  else delete aliases[key]
  return { ...binding, aliases }
}
