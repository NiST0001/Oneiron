export type GroupReception = 'mention' | 'read' | 'auto' | 'silent' | 'off'
export interface ChannelSettings {
  mode: GroupReception
  limit: number
  minutes: number
  tokens: number
  mergeSeconds: number
  maxSeconds: number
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
export const qqBridge = (name?: string) => name === 'napcat' || name === 'llbot'
export const qqProvider = (name?: string) => name === 'qq' || qqBridge(name)

export type QQOutreachRequest = { provider?: 'napcat' | 'llbot' } & (
  | { operation: 'accounts' }
  | { operation: 'friends' | 'groups'; appId: string }
  | { operation: 'send'; appId: string; kind: 'user' | 'group'; id: string; text?: string; face?: number
      file?: string; media?: 'image' | 'record' | 'video' }
)
