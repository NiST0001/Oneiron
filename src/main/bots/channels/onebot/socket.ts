import { DeliveryError } from '../adapter'

// Echoes and outstanding actions belong to one WebSocket, including during login.
export class OneBotSocket {
  private socket: WebSocket
  private next = 0
  private pending = new Map<string, (error?: unknown, data?: unknown) => void>()

  constructor(endpoint: string, token: string, private appId: string) {
    const url = new URL(endpoint)
    if (token) url.searchParams.set('access_token', token)
    this.socket = new WebSocket(url.href)
  }

  call<T>(action: string, params: object, signal: AbortSignal): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      signal.throwIfAborted()
      if (this.socket.readyState !== WebSocket.OPEN) throw new DeliveryError('OneBot 11 offline')
      const echo = String(++this.next)
      const cancel = () => finish(signal.reason)
      const finish = (error?: unknown, data?: unknown) => {
        this.pending.delete(echo)
        signal.removeEventListener('abort', cancel)
        if (error !== undefined) reject(error)
        else resolve(data as T)
      }
      this.pending.set(echo, finish)
      signal.addEventListener('abort', cancel, { once: true })
      try { this.socket.send(JSON.stringify({ action, params, echo })) }
      catch { finish(new DeliveryError('OneBot 11 send failed')) }
    })
  }

  listen(signal: AbortSignal, ready: () => void, receive: (data: unknown) => void) {
    const socket = this.socket
    return new Promise<'authError' | 'reconnecting'>(resolve => {
      let online = false, authError = false
      const close = () => socket.close()
      signal.addEventListener('abort', close, { once: true })
      socket.onerror = close
      socket.onclose = () => {
        online = false
        signal.removeEventListener('abort', close)
        for (const finish of this.pending.values()) finish(new DeliveryError('OneBot 11 disconnected'))
        resolve(authError ? 'authError' : 'reconnecting')
      }
      socket.onopen = async () => {
        const login = await this.call<{ user_id: number | string }>('get_login_info', {}, signal).catch(() => undefined)
        if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
        if (!login || String(login.user_id) !== this.appId) {
          authError = true
          close()
          return
        }
        online = true
        ready()
      }
      socket.onmessage = event => {
        if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
        let frame
        try { frame = JSON.parse(String(event.data)) } catch { return }
        if (frame?.echo != null) {
          const finish = this.pending.get(String(frame.echo))
          if (frame.status === 'ok' && frame.retcode === 0) finish?.(undefined, frame.data)
          else finish?.(new DeliveryError(`OneBot 11 API ${Number(frame.retcode)}`))
        } else if (online) receive(frame)
      }
    })
  }
}
