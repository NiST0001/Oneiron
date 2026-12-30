import { DeliveryError, type Peer, type TextAdapter } from './adapter'
import { ChannelBridge, type BridgeDelivery } from './bridge'
import { parseMessage, content } from './satori/messages'
import { SatoriSocket } from './satori/socket'

interface Contact { id: string; name?: string; nick?: string }
interface Page { data: (Contact | { user: Contact; nick?: string })[]; next?: string }

export class SatoriAdapter extends ChannelBridge<SatoriSocket> implements TextAdapter {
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

  protected async deliver({ socket, peer, input, signal, checkActive, reply }: BridgeDelivery<SatoriSocket>) {
    const channelId = reply ? reply.channelId : peer.kind === 'group' ? peer.id
      : (await socket.call<{ id: string }>('user.channel.create', { user_id: peer.id }, signal)).id
    if (!channelId) throw new DeliveryError('Satori missing channel_id')
    const body = { channel_id: channelId, content: await content(input, reply?.quoteId) }
    checkActive()
    const messages = await socket.call<{ id: string }[]>('message.create', body, signal)
    if (!messages[0]?.id) throw new DeliveryError('Satori missing message id')
    return messages[0].id
  }
}
