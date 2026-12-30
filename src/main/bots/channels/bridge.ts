import { setTimeout as delay } from 'node:timers/promises'
import { DeliveryError, type Account, type ChannelEvents, type IncomingText, type Outgoing, type Peer } from './adapter'
import { withQQMedia } from './qq-media'

interface Socket {
  listen(signal: AbortSignal, ready: () => void, receive: (event: unknown) => void): Promise<'authError' | 'reconnecting'>
}

export interface BridgeDelivery<S> {
  socket: S
  peer: Peer
  input: Outgoing
  signal: AbortSignal
  checkActive(): void
  reply?: { quoteId: string; channelId?: string }
}

export abstract class ChannelBridge<S extends Socket> {
  withMedia = withQQMedia
  private online?: S

  constructor(protected account: Account) {}
  protected abstract connect(): S
  protected abstract parse(event: unknown): IncomingText | undefined
  protected abstract deliver(request: BridgeDelivery<S>): Promise<string>

  async reply(message: IncomingText, text: string, signal: AbortSignal, active?: () => boolean, quoteId = message.id) {
    const peer: Peer = { kind: message.kind === 'group' ? 'group' : 'user', id: message.conversation }
    // Clearing the quote still replies on the original channel.
    const messageId = await this.dispatch(peer, { text }, signal, active, { quoteId, channelId: message.channelId })
    return { messageId }
  }

  send(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean, quoteId?: string) {
    return this.dispatch(peer, input, signal, active, quoteId ? { quoteId } : undefined)
  }

  private async dispatch(peer: Peer, input: Outgoing, signal: AbortSignal, active?: () => boolean, reply?: BridgeDelivery<S>['reply']) {
    const socket = this.connection(signal)
    const checkActive = () => { if (active && !active()) throw new DeliveryError('cancelled') }
    return this.deliver({ socket, peer, input, signal, checkActive, reply })
  }

  async run(events: ChannelEvents, signal: AbortSignal) {
    let retry = 1000
    while (!signal.aborted) {
      let state: 'authError' | 'reconnecting'
      try {
        const socket = this.connect()
        state = await socket.listen(signal, () => {
          retry = 1000
          this.online = socket
          events.state('online')
        }, event => {
          const message = this.parse(event)
          if (message) events.receive(message)
        })
      } catch {
        // WebSocket errors can include credentials in the URL.
        state = 'reconnecting'
      } finally { this.online = undefined }
      if (signal.aborted) return
      events.state(state, state === 'authError' ? 'Login failed' : 'Disconnected')
      await delay(retry, undefined, { signal }).catch(() => {})
      retry = Math.min(60000, retry * 2)
    }
  }

  protected connection(signal: AbortSignal) {
    signal.throwIfAborted()
    if (!this.online) throw new DeliveryError('Channel offline')
    return this.online
  }
}
