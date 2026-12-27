import { readFile } from 'node:fs/promises'
import { DeliveryError, type IncomingText, type Outgoing, type Peer, type TextAdapter } from './adapter'
import { QQBridge } from './bridge'
import { parseMessage } from './milky/messages'
import { MilkySocket } from './milky/socket'

interface Friend { user_id: number; nickname: string; remark: string }
interface Group { group_id: number; group_name: string; remark: string }

export class MilkyAdapter extends QQBridge<MilkySocket> implements TextAdapter {
  protected connect() { return new MilkySocket(this.account) }
  protected parse(event: unknown) { return parseMessage(event, this.account) }

  async contacts(kind: Peer['kind'], signal: AbortSignal) {
    const socket = this.connection(signal)
    if (kind === 'group') {
      const { groups } = await socket.call<{ groups: Group[] }>('get_group_list', {}, signal)
      return groups.map(g => ({ id: String(g.group_id), name: g.remark || g.group_name }))
    }
    const { friends } = await socket.call<{ friends: Friend[] }>('get_friend_list', {}, signal)
    return friends.map(f => ({ id: String(f.user_id), name: f.remark || f.nickname }))
  }

  async reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean, quoteId = message.id) {
    const peer: Peer = { kind: message.kind === 'group' ? 'group' : 'user', id: message.conversation }
    return { messageId: await this.send(peer, { text }, signal, active, quoteId) }
  }

  async send(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean, reply?: string) {
    const socket = this.connection(signal)
    const message: { type: string; data: object }[] = []
    if (reply) message.push({ type: 'reply', data: { message_seq: Number(reply) } })
    if (input.text) message.push({ type: 'text', data: { text: input.text } })
    if (input.face != null) message.push({ type: 'face', data: { face_id: String(input.face) } })
    if (input.file && input.kind) {
      const data = await readFile(input.file, { encoding: 'base64', signal })
      message.push({ type: input.kind, data: { uri: 'base64://' + data } })
    }
    if (active && !active()) throw new DeliveryError('cancelled')
    const group = peer.kind === 'group'
    const result = await socket.call<{ message_seq: number }>(group ? 'send_group_message' : 'send_private_message',
      { [group ? 'group_id' : 'user_id']: Number(peer.id), message }, signal)
    if (!Number.isSafeInteger(result?.message_seq)) throw new DeliveryError('Milky missing message_seq')
    return String(result.message_seq)
  }
}
