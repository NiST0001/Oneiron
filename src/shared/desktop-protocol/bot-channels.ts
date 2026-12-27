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
export const channelNames = { qq: 'QQ 官方机器人', onebot11: 'OneBot 11', napcat: 'OneBot 12', llbot: 'Satori', milky: 'Milky' } as const
export const channelName = (provider: string) => channelNames[provider as keyof typeof channelNames] ?? provider
export const qqBridge = (name?: string) => name === 'onebot11' || name === 'napcat' || name === 'llbot' || name === 'milky'
export const qqProvider = (name?: string) => name === 'qq' || qqBridge(name)

export type QQOutreachRequest = { provider?: keyof typeof channelNames } & (
  | { operation: 'accounts' }
  | { operation: 'friends' | 'groups'; appId: string }
  | { operation: 'send'; appId: string; kind: 'user' | 'group'; id: string; text?: string; face?: number
      file?: string; media?: 'image' | 'record' | 'video' }
)
