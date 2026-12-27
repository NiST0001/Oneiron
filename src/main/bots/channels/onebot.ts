import { readFile } from 'node:fs/promises'
import { basename } from 'node:path'
import { withQQMedia } from './qq-media'
import { DeliveryError, type ChannelMedia, type IncomingText, type Outgoing, type Peer, type TextAdapter } from './adapter'
import { QQBridge } from './bridge'
import { parseMessage, segments } from './onebot/messages'
import { OneBotSocket } from './onebot/socket'

export class OneBotAdapter extends QQBridge<OneBotSocket> implements TextAdapter {
  protected connect() { return new OneBotSocket(this.account.endpoint!, this.account.secret, this.account.appId) }
  protected parse(event: unknown) { return parseMessage(event, this.account) }

  override withMedia = <T>(media: ChannelMedia[], signal: AbortSignal, use: (files: string[]) => Promise<T>) => {
    const socket = this.connection(signal)
    return withQQMedia(media, signal, use, file_id => socket.call('get_file', { file_id, type: 'data' }, signal))
  }

  async contacts(kind: Peer['kind'], signal: AbortSignal) {
    const socket = this.connection(signal)
    if (kind === 'group') {
      const groups = await socket.call<{ group_id: string; group_name: string }[]>('get_group_list', {}, signal)
      return groups.map(group => ({ id: String(group.group_id), name: group.group_name }))
    }
    const friends = await socket.call<{ user_id: string; user_name: string; user_remark?: string; user_displayname?: string }[]>('get_friend_list', {}, signal)
    return friends.map(friend => ({ id: String(friend.user_id), name: friend.user_remark || friend.user_displayname || friend.user_name || friend.user_id }))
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
    const message = await segments(input, async file => {
      const data = await readFile(file, { encoding: 'base64', signal })
      if (active && !active()) throw new DeliveryError('cancelled')
      const result = await socket.call<{ file_id: string }>('upload_file', { type: 'data', name: basename(file), data }, signal)
      if (!result?.file_id) throw new DeliveryError('OneBot 12 missing file_id')
      return result.file_id
    })
    if (active && !active()) throw new DeliveryError('cancelled')
    if (reply) message.unshift({ type: 'reply', data: { message_id: reply } })
    const group = peer.kind === 'group'
    const data = await socket.call<{ message_id: string }>('send_message',
      { detail_type: group ? 'group' : 'private', [group ? 'group_id' : 'user_id']: peer.id, message }, signal)
    if (!data?.message_id) throw new DeliveryError('OneBot 12 missing message_id')
    return data.message_id
  }
}
