import { DeliveryError, type Account } from '../adapter'

const EVENT = 0, PING = 1, PONG = 2, IDENTIFY = 3, READY = 4
interface Login { platform: string; user: { id: string }; status: number; sn: number }

// A READY frame lists every protocol and account served by this Satori instance.
export class SatoriSocket {
  private root: string
  private socket: WebSocket
  private closed = new AbortController()

  constructor(private account: Account) {
    const url = new URL(account.endpoint || 'http://127.0.0.1:5600')
    url.pathname = url.pathname.replace(/\/+$/, '') + '/v1/'
    this.root = url.href
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
    this.socket = new WebSocket(new URL('events', url).href)
  }

  async call<T>(method: string, body: object, signal: AbortSignal): Promise<T> {
    const { appId, secret } = this.account
    const response = await fetch(new URL(method, this.root).href, {
      method: 'POST', body: JSON.stringify(body), signal: AbortSignal.any([signal, this.closed.signal]),
      headers: {
        'Content-Type': 'application/json', 'Satori-Platform': 'ntqq', 'Satori-User-ID': appId,
        ...(secret && { Authorization: `Bearer ${secret}` })
      }
    })
    if (!response.ok) {
      await response.body?.cancel()
      throw new DeliveryError(`Satori ${method} HTTP ${response.status}`)
    }
    return await response.json() as T
  }

  listen(signal: AbortSignal, ready: () => void, receive: (event: unknown) => void, identify?: (ids: string[]) => void) {
    const socket = this.socket, { appId, secret } = this.account
    const matches = (login: Login) => login?.platform === 'ntqq' && login.user?.id === appId
    return new Promise<'authError' | 'reconnecting'>(resolve => {
      let login: Login | undefined, authError = false, awaitingPong = false
      let heartbeat: NodeJS.Timeout | undefined
      const retire = () => {
        clearInterval(heartbeat)
        this.closed.abort(new DeliveryError('Satori disconnected'))
      }
      const close = () => { retire(); socket.close() }
      signal.addEventListener('abort', close, { once: true })
      socket.onerror = close
      socket.onclose = event => {
        retire()
        signal.removeEventListener('abort', close)
        resolve(authError || event.code === 4004 ? 'authError' : 'reconnecting')
      }
      socket.onopen = () => {
        socket.send(JSON.stringify({ op: IDENTIFY, body: { token: secret } }))
        heartbeat = setInterval(() => {
          if (!login || awaitingPong || socket.readyState !== WebSocket.OPEN) return close()
          awaitingPong = true
          socket.send(JSON.stringify({ op: PING, body: {} }))
        }, 10000)
      }
      socket.onmessage = event => {
        if (this.closed.signal.aborted || socket.readyState !== WebSocket.OPEN) return
        let frame
        try { frame = JSON.parse(String(event.data)) } catch { return }
        const body = frame?.body
        if (frame?.op === PONG) awaitingPong = false
        if (frame?.op === READY) {
          if (identify) {
            const logins: Login[] = body?.logins ?? []
            identify(logins.filter(l => l.platform === 'ntqq' && l.status === 1).map(l => l.user?.id))
            return close()
          }
          login = body?.logins?.find(matches)
          if (!login || login.status !== 1) {
            authError = !login
            return close()
          }
          ready()
        }
        if (frame?.op !== EVENT || !login || !matches(body?.login) || body.login.sn !== login.sn) return
        if (body.type === 'login-removed' || (body.type === 'login-updated' && body.login.status !== 1)) return close()
        if (body.type === 'message-created') receive(body)
      }
    })
  }
}
