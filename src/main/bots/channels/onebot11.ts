import { DeliveryError, type ChannelMedia, type IncomingText, type Outgoing, type Peer, type TextAdapter } from './adapter'
import { QQBridge } from './bridge'
import { imageContent } from './onebot11/images'
import { withQQMedia } from './qq-media'
import { OneBotSocket } from './onebot/socket'
import { expand, messageImages } from './onebot11/related'
import { parseMessage, segments } from './onebot11/messages'

export class OneBot11Adapter extends QQBridge<OneBotSocket> implements TextAdapter {
  protected connect() { return new OneBotSocket(this.account.endpoint!, this.account.secret, this.account.appId, 11) }
  protected parse(event: unknown) { return parseMessage(event, this.account) }

  expand(message: IncomingText, signal: AbortSignal) {
    return expand(this.connection(signal), this.account, message, signal)
  }

  messageImages(message: IncomingText, id: string, signal: AbortSignal) {
    return messageImages(this.connection(signal), this.account, message, id, signal)
  }

  image(item: ChannelMedia, signal: AbortSignal) {
    return imageContent(item, signal, file => this.connection(signal).call('get_image', { file }, signal))
  }

  override withMedia = <T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[], positions?: number[]) => Promise<T>) =>
    withQQMedia(media, signal, use, undefined, item => this.image(item, signal))

  async contacts(kind: Peer['kind'], signal: AbortSignal) {
    const socket = this.connection(signal)
    if (kind === 'group') {
      const groups = await socket.call<{ group_id: number; group_name: string }[]>('get_group_list', {}, signal)
      return groups.map(group => ({ id: String(group.group_id), name: group.group_name }))
    }
    const friends = await socket.call<{ user_id: number; nickname: string; remark?: string }[]>('get_friend_list', {}, signal)
    return friends.map(friend => ({ id: String(friend.user_id), name: friend.remark || friend.nickname }))
  }

  async reply(message: IncomingText, text: string, signal: AbortSignal, active = () => true, quoteId = message.id) {
    const peer: Peer = { kind: message.kind === 'group' ? 'group' : 'user', id: message.conversation }
    return { messageId: await this.deliver(peer, { text }, signal, quoteId, active) }
  }

  send(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean): Promise<string> {
    return this.deliver(peer, input, signal, undefined, active)
  }

  private async deliver(peer: Peer, input: Outgoing, signal: AbortSignal, reply?: string, active?: () => boolean) {
    const socket = this.connection(signal)
    const message = await segments(input)
    if (active && !active()) throw new DeliveryError('cancelled')
    if (reply) message.unshift({ type: 'reply', data: { id: reply } })
    const group = peer.kind === 'group'
    const data = await socket.call<{ message_id: string | number }>(group ? 'send_group_msg' : 'send_private_msg',
      { [group ? 'group_id' : 'user_id']: Number(peer.id), message }, signal)
    if (data?.message_id == null) throw new DeliveryError('OneBot 11 missing message_id')
    return String(data.message_id)
  }
}
