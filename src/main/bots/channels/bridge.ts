import { setTimeout as delay } from 'node:timers/promises'
import { DeliveryError, type Account, type ChannelEvents, type IncomingText } from './adapter'
import { withQQMedia } from './qq-media'

interface Socket {
  listen(signal: AbortSignal, ready: () => void, receive: (event: unknown) => void): Promise<'authError' | 'reconnecting'>
}

export abstract class QQBridge<S extends Socket> {
  withMedia = withQQMedia
  private online?: S

  constructor(protected account: Account) {}
  protected abstract connect(): S
  protected abstract parse(event: unknown): IncomingText | undefined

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
      events.state(state, state === 'authError' ? 'QQ login failed' : 'QQ disconnected')
      await delay(retry, undefined, { signal }).catch(() => {})
      retry = Math.min(60000, retry * 2)
    }
  }

  protected connection(signal: AbortSignal) {
    signal.throwIfAborted()
    if (!this.online) throw new DeliveryError('QQ offline')
    return this.online
  }
}
