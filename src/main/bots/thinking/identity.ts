import { isChannelBridge } from '../../../shared/desktop-protocol/bot-channels'
import type { Rhythm } from '../evolution/rhythm'
import type { Observation } from './people'
import type { Psyche } from './psyche'

const isChannel = (id: string) => id.startsWith('channel:')
export const isPeerId = (id: string) => isChannel(id) || id.startsWith('bot:')

// Keep full source IDs for profiles and evidence. Only feedback follows QQ aliases.
export function personKey(id: string) {
  if (!isChannel(id)) return id
  const [, provider, , sender] = id.split(':')
  return isChannelBridge(provider) && sender && /^[1-9]\d*$/.test(sender) ? `qq:${sender}` : id
}

export function identity(rhythm: Rhythm, person: string) {
  const key = personKey(person)
  return rhythm.myQQ?.includes(key) ? 'user' : key
}

export function rememberAccounts(rhythm: Rhythm, update: Psyche['myQQ'], text: string) {
  if (!update) return
  const mentioned = new Set(text.match(/channel:qq:[^\s，,；;。]+|[0-9]+/g))
  const accounts = new Set(rhythm.myQQ)
  for (const key of ['add', 'remove'] as const) {
    const ids = update[key]
    if (!Array.isArray(ids)) continue
    for (const id of ids) {
      if (!mentioned.has(id)) continue
      const person = id.startsWith('channel:qq:') ? id : 'qq:' + id
      if (key === 'add') accounts.add(person)
      else accounts.delete(person)
    }
  }
  rhythm.myQQ = [...accounts]
}

// Only complete speaker IDs in the cited memory count as evidence.
export function memoryPeers(content: string) {
  return [...new Set(content.match(/(?<![\w%:-])(?:channel:(?:[\w%.~-]+:){2,4}[\w%~-]+(?:\.[\w%~-]+)*|bot:[\w-]+)(?![\w%:-])/g))]
}

export function recentLinkPeers(recent: readonly { id: string }[]) {
  return [...new Set(recent.map(line => line.id).filter(isPeerId))]
}

export function observationScope(source: Observation['source']) {
  const peers = new Set(source.peers), linkPeers = new Set(source.linkPeers)
  const external = [...peers].some(isChannel)
  const awake = 'turn' in source && source.turn.startsWith('wake:')
  const tool = 'turn' in source && source.turn.includes(':tool:')
  const localTurn = 'turn' in source && source.peers === undefined && !awake && !tool
  const allowed = (id: string) => isPeerId(id) ? peers.has(id) : !(external && id === 'user')
  return {
    peers, allowed, tool,
    endpoint: (id: string) => allowed(id) || (isPeerId(id) && linkPeers.has(id)),
    byName: (id: string) => id !== 'self' && !isPeerId(id) && allowed(id),
    interacted: (id: string) => id === 'user' ? localTurn : !awake && peers.has(id) && isChannel(id),
    localTurn
  }
}
