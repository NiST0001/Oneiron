import { DeliveryError } from '../adapter'

const metaActions = new Set(['get_latest_events', 'get_supported_actions', 'get_status', 'get_version'])
type Self = { platform: string; user_id: string }
type Status = { bots: { self: Self; online: boolean }[] }

// Echoes and outstanding actions belong to one WebSocket, including during login.
export class OneBotSocket {
  private socket: WebSocket
  private self: Self
  private next = 0
  private pending = new Map<string, (error?: unknown, data?: unknown) => void>()

  constructor(endpoint: string, token: string, appId: string, private version: 11 | 12 = 12) {
    const url = new URL(endpoint)
    if (token) url.searchParams.set('access_token', token)
    this.self = { platform: 'qq', user_id: appId }
    // OneBot 12 selects JSON by text frame, without a required WebSocket subprotocol.
    this.socket = new WebSocket(url.href)
  }

  private matches(self?: Self) {
    return self?.platform === this.self.platform && self.user_id === this.self.user_id
  }

  call<T>(action: string, params: object, signal: AbortSignal): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      signal.throwIfAborted()
      if (this.socket.readyState !== WebSocket.OPEN) throw new DeliveryError(`OneBot ${this.version} offline`)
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
      const self = this.version === 12 && !metaActions.has(action) ? this.self : undefined
      try { this.socket.send(JSON.stringify({ action, params, echo, self })) }
      catch { finish(new DeliveryError(`OneBot ${this.version} send failed`)) }
    })
  }

  listen(signal: AbortSignal, ready: () => void, receive: (data: unknown) => void, identify?: (ids: string[]) => void) {
    const socket = this.socket
    return new Promise<'authError' | 'reconnecting'>(resolve => {
      let connected = false, online = false, authError = false
      const close = () => socket.close()
      signal.addEventListener('abort', close, { once: true })
      socket.onerror = close
      socket.onclose = () => {
        signal.removeEventListener('abort', close)
        for (const finish of this.pending.values()) finish(new DeliveryError(`OneBot ${this.version} disconnected`))
        resolve(authError ? 'authError' : 'reconnecting')
      }
      if (this.version === 11) {
        socket.onopen = async () => {
          const login = await this.call<{ user_id: number | string }>('get_login_info', {}, signal).catch(() => undefined)
          if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
          if (identify && login) {
            identify([String(login.user_id)])
            return close()
          }
          if (!login || String(login.user_id) !== this.self.user_id) {
            authError = true
            close()
            return
          }
          online = true
          ready()
        }
      }
      const status = (data: Status | undefined) => {
        if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
        if (identify && data && Array.isArray(data.bots)) {
          identify(data.bots.filter(b => b.online && b.self?.platform === 'qq').map(b => b.self.user_id))
          return close()
        }
        const bot = data && Array.isArray(data.bots) && data.bots.find(entry => this.matches(entry.self))
        // Subsequent status updates can contain just the accounts that changed.
        if (!bot && online) return
        if (!bot || bot.online !== true) {
          authError = !bot
          close()
        } else if (!online) {
          online = true
          ready()
        }
      }
      socket.onmessage = event => {
        if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
        let frame
        try { frame = JSON.parse(String(event.data)) } catch { return }
        if (typeof frame?.echo === 'string' || (this.version === 11 && frame?.echo != null)) {
          const finish = this.pending.get(String(frame.echo))
          if (frame.status === 'ok' && frame.retcode === 0) finish?.(undefined, frame.data)
          else {
            const code = this.version === 11 && typeof frame.wording === 'string' ? frame.wording.match(/^NERONET_[A-Z0-9_]+/)?.[0] : undefined
            finish?.(new DeliveryError(`OneBot ${this.version} API ${Number(frame.retcode)}` + (code ? ' ' + code : '')))
          }
        } else if (this.version === 11) {
          if (online) receive(frame)
        } else if (!connected) {
          if (frame?.type !== 'meta' || frame.detail_type !== 'connect' || frame.version?.onebot_version !== '12') {
            authError = true
            close()
            return
          }
          connected = true
          // A pushed status can arrive before this snapshot. Never roll it back.
          const snapshot = (data?: Status) => { if (!online) status(data) }
          void this.call<Status>('get_status', {}, signal).then(snapshot, () => snapshot())
        } else if (frame?.type === 'meta' && frame.detail_type === 'status_update') {
          if (!identify) status(frame.status)
        } else if (online && this.matches(frame?.self)) receive(frame)
      }
      if (signal.aborted) close()
    })
  }
}
