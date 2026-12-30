export type GroupReception = 'mention' | 'read' | 'auto' | 'silent' | 'off'
export interface ChannelSettings {
  mode: GroupReception
  limit: number
  minutes: number
  tokens: number
  mergeSeconds: number
  mentionSeconds: number
  cooldownSeconds: number
  images: boolean
  audio: boolean
  proactiveRead: boolean
}

export interface ChannelReadRequest {
  operation: 'list' | 'recent' | 'search' | 'context' | 'unread' | 'members'
  provider?: string
  appId?: string
  room?: string
  query?: string
  seq?: number
  limit?: number
}
export const currentProvider = (name: string) => name === 'napcat' ? 'onebot12' : name === 'llbot' ? 'satori' : name
// Keep existing SQLite keys, conversation IDs and person references stable.
export const storageProvider = (name: string) => name === 'onebot12' ? 'napcat' : name === 'satori' ? 'llbot' : name

export const channelNames = { qq: 'QQ 官方机器人', onebot11: 'OneBot 11', onebot12: 'OneBot 12', satori: 'Satori', milky: 'Milky' } as const
export const channelName = (provider: string) => channelNames[currentProvider(provider) as keyof typeof channelNames] ?? provider
export const isChannelBridge = (name?: string) => name === 'napcat' || name === 'llbot' || name === 'onebot11' || name === 'onebot12' || name === 'satori' || name === 'milky'
export const isMessageProvider = (name?: string) => name === 'qq' || isChannelBridge(name)

export type ChannelOutreachRequest = { provider?: keyof typeof channelNames } & (
  | { operation: 'accounts' }
  | { operation: 'friends' | 'groups'; appId: string }
  | { operation: 'send'; appId: string; kind: 'user' | 'group'; id: string; text?: string; face?: number
      file?: string; media?: 'image' | 'record' | 'video' }
)
