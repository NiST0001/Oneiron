import type { QQGroup } from './qq-groups'
import type { ChannelSettings, GroupReception } from '../../../shared/desktop-protocol/bot-channels'

export type MarketFace = { emoji_id: string; emoji_package_id: string; key: string; summary: string }
export type ReplyPicture = { file: string } | { bytes: Buffer } | { face: MarketFace }

export interface Outgoing { emojiId?: string; pictures?: ReplyPicture[]; text?: string; file?: string; kind?: 'image' | 'video' | 'record'; face?: number }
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

export interface ChannelMedia { face?: MarketFace; author?: string; origin?: string; fileId?: string; url: string; name: string; mime: string }

export interface IncomingText {
  notice?: Record<string, unknown>
  forwards?: string[]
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
  manage?(request: import('../../../shared/bots').ChannelManageRequest, signal: AbortSignal): Promise<unknown>
  chat?(message: IncomingText, request: import('../../../shared/bots').ChannelChatRequest, signal: AbortSignal,
    active: () => boolean): Promise<import('./onebot11/chat').ChatResult>
  favorite?(request: import('./onebot11/favorites').FavoriteAction, signal: AbortSignal): Promise<unknown>
  favoriteImage?(emojiId: string, signal: AbortSignal): Promise<{ bytes: Buffer; mime: string }>
  expand?(message: IncomingText, signal: AbortSignal): Promise<void>
  messageImages?(message: IncomingText, id: string, signal: AbortSignal): Promise<ChannelMedia[]>
  image?(item: ChannelMedia, signal: AbortSignal): Promise<{ bytes: Buffer; mime: string }>
  groupState?(room: string, signal: AbortSignal): Promise<QQGroup>
  withMedia?<T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[], positions?: number[]) => Promise<T>): Promise<T>
  send?(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean): Promise<string | { id: string; refIdx: string }>
  contacts?(kind: Peer['kind'], signal: AbortSignal): Promise<{ id: string; name: string }[]>
  expiresAt?(message: IncomingText): number | undefined
  run(events: ChannelEvents, signal: AbortSignal): Promise<void>
  replyMany?(message: IncomingText, lines: ReplyLine[], signal: AbortSignal, active: () => boolean): ReturnType<TextAdapter['reply']>
  reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean, quoteId?: string): Promise<void | { sent?: string; rest?: string; restLines?: ReplyLine[]; messageId?: string; parts?: ReplyPart[] }>
}
export type AdapterFactory = (account: Account) => TextAdapter
