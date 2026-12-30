import type { Account } from './adapter'
import { SatoriSocket } from './satori/socket'
import { milkyEndpoint, MilkySocket } from './milky/socket'
import { OneBotSocket } from './onebot/socket'

export function bridgeEndpoint(provider: string, address: string | undefined, appId: string) {
  const httpRoot = provider === 'milky' ? milkyEndpoint : provider === 'satori' ? 'http://127.0.0.1:5600' : undefined
  const endpoint = address?.trim() || httpRoot || 'ws://127.0.0.1:3001'
  const protocols = httpRoot ? ['http:', 'https:'] : ['ws:', 'wss:']
  const url = URL.parse(endpoint)
  if (appId && !/^\d+$/.test(appId)) throw new Error('机器人账号请填写数字 ID或留空。')
  if (!url || !protocols.includes(url.protocol) || url.username || url.password || url.search || url.hash) {
    if (provider === 'milky') throw new Error('请填写 Milky 服务根地址，Token 单独填写')
    throw new Error(httpRoot ? '请填写 Satori 服务根地址，Token 单独填写' : '请填写正向 WebSocket 地址，Access Token 单独填写')
  }
  return endpoint
}

// Probe only on an explicit bind. Resolve the real key before looking up saved settings or secrets.
export async function identifyAccount(account: Account, signal: AbortSignal) {
  if (account.secret === 'env') throw new Error('使用 env 时请填写机器人账号 ID，以定位环境变量。')
  signal.throwIfAborted()
  let ids: string[] = []
  try {
    if (account.provider === 'milky') {
      ids = [await new MilkySocket(account).loginId(signal)]
    } else {
      const socket = account.provider === 'satori' ? new SatoriSocket(account)
        : new OneBotSocket(account.endpoint!, account.secret, '', account.provider === 'onebot11' ? 11 : 12)
      await socket.listen(signal, () => {}, () => {}, found => { ids = found })
    }
  } catch { /* Keep connection URLs and tokens out of the UI. */ }
  signal.throwIfAborted()
  const online = [...new Set(ids.filter(id => /^\d+$/.test(id)))]
  if (online.length > 1) throw new Error('检测到多个在线账号，请填写要绑定的机器人账号 ID。')
  if (!online[0]) throw new Error('未识别到在线账号，请检查服务地址、登录状态和 Token，或手动填写 账号 ID。')
  return online[0]
}
