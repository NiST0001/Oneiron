import { DeliveryError, type ChannelMedia, type IncomingText, type Peer, type TextAdapter } from './adapter'
import { ChannelBridge, type BridgeDelivery } from './bridge'
import { attachmentBytes, chatAction } from './onebot11/chat'
import { manage } from './onebot11/manage'
import { favorite, favoriteImage, type FavoriteAction } from './onebot11/favorites'
import { imageContent } from './onebot11/images'
import { withQQMedia } from './qq-media'
import { OneBotSocket } from './onebot/socket'
import { expand, messageImages } from './onebot11/related'
import { parseMessage, segments } from './onebot11/messages'

export class OneBot11Adapter extends ChannelBridge<OneBotSocket> implements TextAdapter {
  protected connect() { return new OneBotSocket(this.account.endpoint!, this.account.secret, this.account.appId, 11) }
  protected parse(event: unknown) { return parseMessage(event, this.account) }

  manage(request: import('../../../shared/bots').ChannelManageRequest, signal: AbortSignal) {
    return manage(this.connection(signal), this.account, request, signal)
  }

  chat(message: IncomingText, request: import('../../../shared/bots').ChannelChatRequest, signal: AbortSignal, active: () => boolean) {
    return chatAction(this.connection(signal), this.account, message, request, signal, active)
  }

  favorite(request: FavoriteAction, signal: AbortSignal) {
    return favorite(this.connection(signal), request, signal)
  }

  favoriteImage(emojiId: string, signal: AbortSignal) {
    return favoriteImage(this.connection(signal), emojiId, signal)
  }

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
    withQQMedia(media, signal, use, undefined, async item => {
      if (item.mime.startsWith('image/')) return this.image(item, signal)
      const bytes = await attachmentBytes(this.connection(signal), item.fileId!, signal, undefined, item.mime === 'audio/wav')
      return { bytes, mime: item.mime }
    })

  async contacts(kind: Peer['kind'], signal: AbortSignal) {
    const socket = this.connection(signal)
    if (kind === 'group') {
      const groups = await socket.call<{ group_id: number; group_name: string }[]>('get_group_list', {}, signal)
      return groups.map(group => ({ id: String(group.group_id), name: group.group_name }))
    }
    const friends = await socket.call<{ user_id: number; nickname: string; remark?: string }[]>('get_friend_list', {}, signal)
    return friends.map(friend => ({ id: String(friend.user_id), name: friend.remark || friend.nickname }))
  }

  protected async deliver({ socket, peer, input, signal, checkActive, reply }: BridgeDelivery<OneBotSocket>) {
    const message = await segments(input)
    checkActive()
    if (reply?.quoteId) message.unshift({ type: 'reply', data: { id: reply.quoteId } })
    const group = peer.kind === 'group'
    const action = input.emojiId ? 'send_custom_face' : group ? 'send_group_msg' : 'send_private_msg'
    const data = await socket.call<{ message_id: string | number }>(action, {
      [group ? 'group_id' : 'user_id']: Number(peer.id),
      ...(input.emojiId ? { emoji_id: input.emojiId } : { message })
    }, signal)
    if (data?.message_id == null) throw new DeliveryError('OneBot 11 missing message_id')
    return String(data.message_id)
  }
}
