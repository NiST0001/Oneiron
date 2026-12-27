import { DeliveryError, type IncomingText, type Outgoing, type Peer, type TextAdapter } from './adapter'
import { QQBridge } from './bridge'
import { parseMessage, content } from './llbot/messages'
import { SatoriSocket } from './llbot/socket'

interface Contact { id: string; name?: string; nick?: string }
interface Page { data: (Contact | { user: Contact; nick?: string })[]; next?: string }

export class LLBotAdapter extends QQBridge<SatoriSocket> implements TextAdapter {
  protected connect() { return new SatoriSocket(this.account) }
  protected parse(event: unknown) { return parseMessage(event, this.account) }

  async contacts(kind: Peer['kind'], signal: AbortSignal) {
    const socket = this.connection(signal), method = kind === 'group' ? 'guild.list' : 'friend.list'
    const contacts: { id: string; name: string }[] = []
    let next: string | undefined
    do {
      const page: Page = await socket.call<Page>(method, { next }, signal)
      for (const entry of page.data) {
        const peer = 'user' in entry ? entry.user : entry
        contacts.push({ id: peer.id, name: entry.nick || peer.nick || peer.name || peer.id })
      }
      next = page.next
    } while (next)
    return contacts
  }

  async reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean, quoteId = message.id) {
    const messageId = await this.deliver(this.connection(signal), message.channelId, { text }, signal, active, quoteId)
    return { messageId }
  }

  async send(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean) {
    const socket = this.connection(signal)
    const channel = peer.kind === 'group' ? peer : await socket.call<{ id: string }>('user.channel.create', { user_id: peer.id }, signal)
    return this.deliver(socket, channel.id, input, signal, active)
  }

  private async deliver(socket: SatoriSocket, channelId: string | undefined, input: Outgoing, signal: AbortSignal,
    active?: () => boolean, replyId?: string) {
    if (!channelId) throw new DeliveryError('Satori missing channel_id')
    const body = { channel_id: channelId, content: await content(input, replyId) }
    if (active && !active()) throw new DeliveryError('cancelled')
    const messages = await socket.call<{ id: string }[]>('message.create', body, signal)
    if (!messages[0]?.id) throw new DeliveryError('Satori missing message id')
    return messages[0].id
  }
}
