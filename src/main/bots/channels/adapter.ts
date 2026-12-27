import type { QQGroup } from './qq-groups'
import type { ChannelSettings, GroupReception } from '../../../shared/desktop-protocol/bot-channels'

export interface Outgoing { text?: string; file?: string; kind?: 'image' | 'video' | 'record'; face?: number }
export interface Peer { kind: 'user' | 'group'; id: string }

export interface Account {
  blocked?: Peer[]
  aliases?: Record<string, string>
  endpoint?: string
  groupMode?: GroupReception
  settings?: Partial<ChannelSettings>
  rooms?: Record<string, Partial<ChannelSettings>>
  botId: string
  provider: string
  appId: string
  secret: string
}

export interface ChannelMedia { fileId?: string; url: string; name: string; mime: string }

export interface IncomingText {
  media?: ChannelMedia[]
  channelId?: string
  quoteId?: string
  messageIndex?: string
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

export interface ReplyLine { text: string; pause: number; quoteSeq?: number | null }
export interface ReplyPart { id: string; text: string; refIdx?: string }

export class DeliveryError extends Error {
  constructor(message: string, readonly sent = '', readonly parts?: ReplyPart[]) { super(message) }
}

export type ConnectionState = 'connecting' | 'online' | 'reconnecting' | 'authError'
export interface ChannelEvents {
  state(value: ConnectionState, detail?: string): void
  group?(room: string, state: QQGroup, reset: boolean): void
  receive(message: IncomingText): void
}

// Each instance owns one platform login. run settles after its socket has closed.
export interface TextAdapter {
  groupState?(room: string, signal: AbortSignal): Promise<QQGroup>
  withMedia?<T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[]) => Promise<T>): Promise<T>
  send?(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean): Promise<string | { id: string; refIdx: string }>
  contacts?(kind: Peer['kind'], signal: AbortSignal): Promise<{ id: string; name: string }[]>
  expiresAt?(message: IncomingText): number | undefined
  run(events: ChannelEvents, signal: AbortSignal): Promise<void>
  replyMany?(message: IncomingText, lines: ReplyLine[], signal: AbortSignal, active: () => boolean): ReturnType<TextAdapter['reply']>
  reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean, quoteId?: string): Promise<void | { sent?: string; rest?: string; restLines?: ReplyLine[]; messageId?: string; parts?: ReplyPart[] }>
}
export type AdapterFactory = (account: Account) => TextAdapter
