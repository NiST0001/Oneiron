import type { Account, ChannelMedia, IncomingText } from '../adapter'
import type { OneBotSocket } from '../onebot/socket'
import { groupSettings } from '../settings'
import { messageParts } from './messages'

type Source = Pick<OneBotSocket, 'call'>
type Node = {
  user_id?: number; sender?: { user_id?: number; nickname?: string; card?: string }
  message?: unknown; content?: unknown; data?: Node
}
export type Message = Node & { time?: number; message_type: string; group_id?: number; target_id?: number; message_id: number }

export const blocked = (account: Account, id: string) => account.blocked?.some(p => p.kind === 'user' && p.id === id)
const pictures = (items: ChannelMedia[], author: string) => items.filter(item => item.mime.startsWith('image/')).map(item => ({ ...item, author }))

export async function forwarded(socket: Source, account: Account, ids: string[], signal: AbortSignal) {
  const seen = new Set<string>(), media: ChannelMedia[] = [], lines: string[] = []
  async function visit(id: string) {
    if (seen.has(id)) return
    seen.add(id)
    const result = await socket.call<{ messages: Node[] }>('get_forward_msg', { id }, signal).catch(() => {
      signal.throwIfAborted()
      return undefined
    })
    if (!result?.messages?.length) {
      lines.push(result ? '[合并转发未返回内容]' : '[合并转发读取失败，请检查连接或转发是否过期]')
      return
    }
    for (const row of result.messages) {
      const node = row.data ?? row
      const sender = String(node.user_id ?? node.sender?.user_id ?? '')
      if (blocked(account, sender)) continue
      const part = messageParts(node.message ?? node.content, account)
      const images = pictures(part.media, sender)
      const name = node.sender?.card || node.sender?.nickname || sender || '未知'
      lines.push(`转发 · ${name}：${part.text}` + (images.length ? `（图片编号 ${images.map((_, i) => media.length + i + 1).join('、')}）` : ''))
      media.push(...images)
      for (const next of part.forwards) await visit(next)
    }
  }
  for (const id of ids) await visit(id)
  return { media, lines }
}

export function inConversation(original: Message, account: Account, current: IncomingText) {
  const sender = String(original.user_id ?? original.sender?.user_id)
  const group = original.message_type === 'group'
  const room = group ? original.group_id : sender === account.appId ? original.target_id : sender
  return group === (current.kind === 'group') && String(room) === current.conversation && !blocked(account, sender)
}

export async function getMessage(socket: Source, account: Account, current: IncomingText, id: string, signal: AbortSignal) {
  const original = await socket.call<Message>('get_msg', { message_id: Number(id) }, signal)
  if (String(original.message_id) !== id || !inConversation(original, account, current)) throw new Error('当前聊天中未找到该消息')
  return original
}

export async function messageImages(socket: Source, account: Account, current: IncomingText, id: string, signal: AbortSignal) {
  const original = await getMessage(socket, account, current, id, signal)
  const sender = String(original.user_id ?? original.sender?.user_id)
  const part = messageParts(original.message, account)
  const nested = await forwarded(socket, account, part.forwards, signal)
  return [...pictures(part.media, sender), ...nested.media]
}

export async function expand(socket: Source, account: Account, message: IncomingText, signal: AbortSignal) {
  const { media, lines } = await forwarded(socket, account, message.forwards ?? [], signal)
  const images = message.kind !== 'group' || groupSettings(account, message.conversation).images
  if (images && message.quoteId) {
    const quoted = await messageImages(socket, account, message, message.quoteId, signal).catch(() => {
      signal.throwIfAborted()
      return []
    })
    if (quoted.length) {
      lines.push(`引用原图（末尾 ${quoted.length} 张，来源：${quoted.map(image => image.author).join('、')}）`)
      media.push(...quoted.map(item => ({ ...item, origin: message.quoteId })))
    }
  }
  if (lines.length) message.text += '\n' + lines.join('\n')
  if (images && media.length) message.media = [...message.media ?? [], ...media]
}
