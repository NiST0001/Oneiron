export type GroupReception = 'mention' | 'auto' | 'off'
export const qqBridge = (name?: string) => name === 'napcat' || name === 'llbot'
export const qqProvider = (name?: string) => name === 'qq' || qqBridge(name)

export type QQOutreachRequest = { provider?: 'napcat' | 'llbot' } & (
  | { operation: 'accounts' }
  | { operation: 'friends' | 'groups'; appId: string }
  | { operation: 'send'; appId: string; kind: 'user' | 'group'; id: string; text?: string; face?: number
      file?: string; media?: 'image' | 'record' | 'video' }
)
