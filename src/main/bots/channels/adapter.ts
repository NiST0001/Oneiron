import type { GroupReception } from '../../../shared/desktop-protocol/bot-channels'

export interface Outgoing { text?: string; file?: string; kind?: 'image' | 'video' | 'record'; face?: number }
export interface Peer { kind: 'user' | 'group'; id: string }

export interface Account {
  blocked?: Peer[]
  aliases?: Record<string, string>
  endpoint?: string
  groupMode?: GroupReception
  botId: string
  provider: string
  appId: string
  secret: string
}

export interface ChannelMedia { url: string; name: string; mime: string }

export interface IncomingText {
  media?: ChannelMedia[]
  channelId?: string
  optionalReply?: boolean
  id: string
  kind: 'direct' | 'group'
  conversation: string
  sender: string
  timestamp?: number
  expiresAt?: number
  nickname?: string
  text: string
}

export class DeliveryError extends Error {
  constructor(message: string, readonly sent = '') { super(message) }
}

export type ConnectionState = 'connecting' | 'online' | 'reconnecting' | 'authError'
export interface ChannelEvents {
  state(value: ConnectionState, detail?: string): void
  receive(message: IncomingText): void
}

// Each instance owns one platform login. run settles after its socket has closed.
export interface TextAdapter {
  withMedia?<T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[]) => Promise<T>): Promise<T>
  send?(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean): Promise<string>
  contacts?(kind: Peer['kind'], signal: AbortSignal): Promise<{ id: string; name: string }[]>
  expiresAt?(message: IncomingText): number | undefined
  run(events: ChannelEvents, signal: AbortSignal): Promise<void>
  reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean): Promise<void | { sent: string; rest: string }>
}
export type AdapterFactory = (account: Account) => TextAdapter
