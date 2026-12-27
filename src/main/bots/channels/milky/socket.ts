import { DeliveryError, type Account } from '../adapter'

export const milkyEndpoint = 'http://127.0.0.1:3000'

export class MilkySocket {
  private root: URL
  private closed = new AbortController()

  constructor(private account: Account) {
    this.root = new URL(account.endpoint || milkyEndpoint)
    this.root.pathname = this.root.pathname.replace(/\/+$/, '') + '/'
  }

  async call<T>(method: string, body: object, signal: AbortSignal): Promise<T> {
    const { secret } = this.account
    const response = await fetch(new URL('api/' + method, this.root).href, {
      method: 'POST', body: JSON.stringify(body), signal: AbortSignal.any([signal, this.closed.signal]),
      headers: { 'Content-Type': 'application/json', ...(secret && { Authorization: `Bearer ${secret}` }) }
    })
    if (!response.ok) {
      await response.body?.cancel()
      if (response.status === 401 || response.status === 403) this.authError = true
      throw new DeliveryError(`Milky ${method} HTTP ${response.status}`)
    }
    const result = await response.json() as { status: string; retcode: number; data: T }
    if (result.status !== 'ok') throw new DeliveryError(`Milky ${method} failed (${result.retcode})`)
    return result.data
  }

  async loginId(signal: AbortSignal) {
    const login = await this.call<{ uin: number }>('get_login_info', {}, signal)
    return String(login.uin)
  }

  private authError = false

  async listen(signal: AbortSignal, ready: () => void, receive: (event: unknown) => void) {
    const { appId, secret } = this.account
    try {
      if (await this.loginId(signal) !== appId) return 'authError' as const
    } catch {
      return this.authError ? 'authError' as const : 'reconnecting' as const
    }
    signal.throwIfAborted()
    const url = new URL('event', this.root)
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
    if (secret) url.searchParams.set('access_token', secret)
    const socket = new WebSocket(url.href)
    return new Promise<'authError' | 'reconnecting'>(resolve => {
      const retire = () => this.closed.abort(new DeliveryError('Milky disconnected'))
      const close = () => { retire(); socket.close() }
      signal.addEventListener('abort', close, { once: true })
      socket.onerror = close
      socket.onclose = () => {
        retire()
        signal.removeEventListener('abort', close)
        resolve(this.authError ? 'authError' : 'reconnecting')
      }
      socket.onopen = () => { if (!this.closed.signal.aborted) ready() }
      socket.onmessage = event => {
        if (this.closed.signal.aborted) return
        let frame
        try { frame = JSON.parse(String(event.data)) } catch { return }
        if (String(frame?.self_id) !== appId) return
        if (frame.event_type === 'bot_offline') return close()
        if (frame.event_type === 'message_receive') receive(frame.data)
      }
    })
  }
}
