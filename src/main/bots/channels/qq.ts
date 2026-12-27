import { setTimeout as delay } from 'node:timers/promises'
import { DeliveryError, type Account, type ChannelEvents, type IncomingText, type ReplyLine, type ReplyPart, type TextAdapter } from './adapter'
import { qqMedia, qqMediaLabel, withQQMedia, type QQAttachment } from './qq-media'
import type { Outgoing, Peer } from './adapter'
import { uploadGroupMedia } from './qq-upload'
import { groupEvent, groupState, type BotState } from './qq-groups'
import { groupSettings } from './settings'
import { pauseReply } from './replies'

const api = 'https://api.bot.qq.com'
interface QQElement {
  content?: string; message_type?: number
  msg_elements?: QQElement[]
  attachments?: QQAttachment[]
  mentions?: { id?: string; member_openid?: string; username?: string; member_nickname?: string; is_you?: boolean; scope?: string }[]
  ark_data?: { prompt?: string }
  nudge?: { to?: { is_you?: boolean } }
}
interface QQMessage extends QQElement {
  id: string; group_openid?: string; timestamp?: string
  message_scene?: { ext?: string[] }
  message_reference?: { message_id?: string }
  author?: { bot?: boolean; member_nickname?: string; username?: string; nickname?: string; user_openid?: string; member_openid?: string; id?: string }
}

function qqElements(root: QQElement) {
  const elements: QQElement[] = []
  const stack = [root]
  while (stack.length) {
    const element = stack.pop()!
    elements.push(element)
    const children = element.msg_elements ?? []
    for (let i = children.length - 1; i >= 0; i--) stack.push(children[i]!)
  }
  return elements
}

function elementText(element: QQElement) {
  const content = element.content?.trim()
  const prompt = element.ark_data?.prompt?.trim()
  return prompt && content && prompt !== content ? `${content} ${prompt}` : content || prompt
}

export function qqText(event: string, data: QQMessage, account?: Account): IncomingText | undefined {
  const full = event === 'GROUP_MESSAGE_CREATE'
  const group = full || event === 'GROUP_AT_MESSAGE_CREATE'
  if (!group && event !== 'C2C_MESSAGE_CREATE') return
  const sender = (group ? data.author?.member_openid : data.author?.user_openid) || data.author?.id
  const conversation = group ? data.group_openid : sender
  const elements = qqElements(data)
  const mentions = elements.flatMap(e => e.mentions ?? [])
  const optional = full && !mentions.some(m => m.is_you && m.scope !== 'all') && !elements.some(e => e.nudge?.to?.is_you)
  if (group && conversation) {
    const mode = groupSettings(account ?? {}, conversation).mode
    if (data.author?.bot || mode === 'off' || (optional && mode === 'mention')) return
  }
  const index = (key: string) => data.message_scene?.ext?.find(e => e.startsWith(key + '='))?.slice(key.length + 1)
  const quoteId = data.message_reference?.message_id || (group && index('ref_msg_idx'))
  const messageIndex = group && index('msg_idx')
  // QQ may mirror element content and attachments on the envelope.
  const nested = elements.slice(1)
  const media = qqMedia(data.attachments ?? [])
  const topUrls = new Set(media.map(item => item.url))
  for (const item of qqMedia(nested.flatMap(e => e.attachments ?? []))) {
    if (!topUrls.has(item.url)) media.push(item)
  }
  const top = elementText(data)
  const fragments = nested.map(elementText).filter(Boolean)
  const raw = top && (top === fragments.join(' ') || top === fragments.join(''))
    ? top : [top, ...fragments.filter(text => text !== top)].filter(Boolean).join(' ')
  const body = group ? raw.replace(/<@([^>]+)>/g, (token, id) => {
    if (id === 'all') return '@全体成员'
    const user = mentions.find(m => m.member_openid === id || m.id === id)
    if (user?.is_you) return ''
    const name = user?.member_nickname || user?.username
    return name ? '@' + name + ' (' + id + ')' : token
  }).trim() : raw
  const text = group
    ? [body, ...media.map(qqMediaLabel)].filter(Boolean).join(' ') || (optional ? '[群消息]' : '[提及机器人]')
    : body || media.map(qqMediaLabel).join(' ')
  if (sender && conversation && text && data.id) {
    const parsed = Date.parse(data.timestamp ?? '')
    const timestamp = Number.isFinite(parsed) ? parsed : Date.now()
    return { timestamp, expiresAt: timestamp + 3600000, nickname: data.author?.member_nickname || data.author?.nickname || data.author?.username,
      kind: group ? 'group' : 'direct', id: data.id, sender, conversation, text,
      ...(optional ? { optionalReply: true } : {}), ...(messageIndex ? { messageIndex } : {}),
      ...(quoteId ? { quoteId } : {}), ...(media.length ? { media } : {}) }
  }
}

// Stay within a conservative UTF-8 text payload, preferably ending at a line break.
export function qqParts(text: string, bytes = 4000) {
  const parts: string[] = []
  let part = '', size = 0
  for (const char of text) {
    const length = Buffer.byteLength(char)
    if (size + length > bytes) {
      const line = part.lastIndexOf('\n') + 1
      const end = line > part.length / 2 ? line : part.length
      parts.push(part.slice(0, end))
      part = part.slice(end)
      size = Buffer.byteLength(part)
    }
    part += char
    size += length
  }
  if (part) parts.push(part)
  return parts
}

export function qqReply(message: IncomingText, text: string, seq = 1) {
  const target = message.kind === 'group' ? 'groups' : 'users'
  return { path: `/v2/${target}/${encodeURIComponent(message.conversation)}/messages`,
    body: { msg_type: 0, content: text, msg_id: message.id, msg_seq: seq } }
}

class AuthError extends Error {}
class QQFailure extends DeliveryError {}

export class QQAdapter implements TextAdapter {
  withMedia = withQQMedia
  private token = ''
  private expires = 0
  private loginSignal?: AbortSignal
  private refreshing?: Promise<string>
  private session?: string
  private seq: number | null = null

  constructor(private account: Account) {}

  expiresAt(message: IncomingText) { return (message.timestamp ?? Date.now()) + 3600000 }

  private async refresh() {
    const { appId, secret: clientSecret } = this.account
    const response = await fetch(`${api}/app/getAppAccessToken`, { method: 'POST', signal: this.loginSignal,
      headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ appId, clientSecret }) })
    const data = await response.json() as { access_token?: string; expires_in: string | number; err_code?: number; code?: number }
    if (!response.ok || !data.access_token) throw new AuthError(`QQ Auth: ${data.err_code || data.code || response.status}`)
    this.expires = Date.now() + (Number(data.expires_in) - 60) * 1000
    return this.token = `QQBot ${data.access_token}`
  }

  private authorization(signal: AbortSignal) {
    signal.throwIfAborted()
    if (Date.now() < this.expires) return this.token
    return this.refreshing ??= this.refresh().finally(() => { this.refreshing = undefined })
  }

  private async request(path: string, signal: AbortSignal, body?: object, active?: () => boolean) {
    const authorization = await this.authorization(signal)
    signal.throwIfAborted()
    if (active && !active()) throw new QQFailure('cancelled')
    const response = await fetch(api + path, { signal, method: body ? 'POST' : 'GET',
      headers: { Authorization: authorization, 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
    if (response.status === 401) {
      if (authorization === this.token) this.expires = 0
      throw new AuthError('QQ HTTP 401')
    }
    const raw = await response.text()
    const data = (raw ? JSON.parse(raw) : {}) as {
      code?: number; err_code?: number; url?: string; id?: string; ext_info?: { ref_idx?: string }
    }
    const code = Number(data.err_code) || Number(data.code)
    if (!response.ok || code) throw new QQFailure(`QQ HTTP ${response.status} / API ${code || 0}`)
    return data
  }

  async send(peer: Peer, input: Outgoing, signal: AbortSignal, active = () => true) {
    if (peer.kind !== 'group' || input.face != null) throw new Error('QQ 官方渠道支持主动发送群文字、图片、语音或视频')
    const post = (action: string, body: object) =>
      this.request(`/v2/groups/${encodeURIComponent(peer.id)}/${action}`, signal, body, active)
    const media = input.file && input.kind ? await uploadGroupMedia(input.file, input.kind, post, signal, active) : undefined
    const result = await post('messages', { msg_type: media ? 7 : 0, content: input.text, media })
    if (!result.id) throw new Error('QQ 未返回消息编号，请核对群内发送结果')
    const refIdx = result.ext_info?.ref_idx
    return refIdx ? { id: result.id, refIdx } : result.id
  }

  async groupState(room: string, signal: AbortSignal) {
    const state = await this.request(`/v2/groups/${encodeURIComponent(room)}/bot_state`, signal) as BotState
    if (typeof state.allow_proactive_msg !== 'boolean' || !state.recv_msg_setting) throw new QQFailure('QQ 群状态缺少权限信息')
    return groupState(state)
  }

  reply(message: IncomingText, text: string, signal: AbortSignal, active = () => true) {
    return this.replyMany(message, [{ text, pause: 0 }], signal, active)
  }

  async replyMany(message: IncomingText, lines: ReplyLine[], signal: AbortSignal, active: () => boolean) {
    const limit = message.kind === 'direct' ? 4 : 5
    const parts = lines.flatMap(line => qqParts(line.text).map((text, i) => ({
      text, start: i === 0, pause: i === 0 ? line.pause : 0
    })))
    const more = parts.length > limit
    const batch = more ? parts.slice(0, limit - 1) : parts
    if (more) batch.push({ text: '回复较长，请发送「继续」查看后续内容。', start: true, pause: 0 })
    const receipts: ReplyPart[] = []
    let sent = ''
    for (const [index, { text: part, start, pause }] of batch.entries()) {
      const { path, body } = qqReply(message, part, index + 1)
      try {
        if (pause) await pauseReply(pause, signal, message.expiresAt)
        if (!active()) throw new QQFailure('cancelled')
        const result = await this.request(path, signal, body, active)
        const refIdx = result.ext_info?.ref_idx
        if (result.id) receipts.push({ id: result.id, text: part, ...(refIdx ? { refIdx } : {}) })
      } catch (error) {
        const reason = error instanceof QQFailure || error instanceof AuthError ? error.message : 'QQ network error'
        throw new QQFailure(`${reason} (${index + 1}/${batch.length})`, sent, receipts)
      }
      if (!more || index < limit - 1) sent += (index && start ? '\n' : '') + part
    }
    // A continuation starts immediately. Preserve later boundaries and pauses, including mid-line splits.
    const restLines: ReplyLine[] = []
    if (more) for (const { text, start, pause } of parts.slice(limit - 1)) {
      if (start || !restLines.length) restLines.push({ text, pause: restLines.length ? pause : 0 })
      else restLines.at(-1)!.text += text
    }
    const rest = restLines.map(({ text, pause }, i) =>
      (i ? `\n[[NEXT:${pause / 1000}]]\n` : '') + text).join('')
    const messageId = receipts[0]?.id
    return { sent, rest, ...(more && { restLines }), ...(messageId ? { messageId } : {}),
      ...(batch.length > 1 || receipts[0]?.refIdx ? { parts: receipts } : {}) }
  }

  async run(events: ChannelEvents, signal: AbortSignal) {
    this.loginSignal = signal
    let url: string | undefined
    let retry = 1000
    while (!signal.aborted) {
      try {
        url ??= (await this.request('/gateway', signal)).url
        if (!url) throw new Error('Missing QQ gateway')
        const token = await this.authorization(signal)
        signal.throwIfAborted()
        await this.connect(url, token, events, signal, () => { retry = 1000 })
        if (!signal.aborted) events.state('reconnecting')
      } catch (error) {
        if (signal.aborted) return
        if (retry >= 30000) url = undefined
        events.state(error instanceof AuthError ? 'authError' : 'reconnecting',
          error instanceof AuthError || error instanceof QQFailure ? error.message : 'QQ network error')
      }
      await delay(retry, undefined, { signal }).catch(() => {})
      retry = Math.min(60000, retry * 2)
    }
  }

  private connect(url: string, token: string, events: ChannelEvents, signal: AbortSignal, ready: () => void) {
    return new Promise<void>((resolve, reject) => {
      const socket = new WebSocket(url)
      const close = () => socket.close()
      const send = (op: number, d: unknown) => socket.send(JSON.stringify({ op, d }))
      let heartbeat: NodeJS.Timeout | undefined
      let awaitingAck = false
      signal.addEventListener('abort', close, { once: true })
      socket.onclose = ({ code }) => {
        clearInterval(heartbeat)
        signal.removeEventListener('abort', close)
        if ([4004, 4006, 4007].includes(code)) { this.session = undefined; this.seq = null }
        if (code === 4004) {
          if (token === this.token) this.expires = 0
          reject(new AuthError('QQ WS 4004'))
        }
        else if (code >= 1001) reject(new QQFailure(`QQ WS ${code}`))
        else resolve()
      }
      socket.onmessage = event => {
        if (signal.aborted || socket.readyState !== WebSocket.OPEN) return
        let frame
        try { frame = JSON.parse(String(event.data)) } catch { close(); return }
        const { op, d, s, t } = frame
        switch (op) {
          case 10:
            if (this.session) send(6, { token, session_id: this.session, seq: this.seq })
            else send(2, { token, intents: 1 << 25, shard: [0, 1], properties: {} })
            heartbeat = setInterval(() => {
              if (socket.readyState !== WebSocket.OPEN) return
              if (awaitingAck) return close()
              send(1, this.seq)
              awaitingAck = true
            }, d.heartbeat_interval)
            break
          case 11: awaitingAck = false; break
          case 1: send(1, this.seq); break
          case 9: this.session = undefined; this.seq = null; close(); break
          case 7: close(); break
          case 0: {
            this.seq = s
            if (t === 'READY' || t === 'RESUMED') {
              if (t === 'READY') this.session = d.session_id
              ready()
              events.state('online')
            } else {
              const state = d?.group_openid && groupEvent(t, d)
              if (state) {
                events.group?.(d.group_openid, state, t === 'GROUP_ADD_ROBOT')
                break
              }
              const message = qqText(t, d, this.account)
              if (message) events.receive(message)
            }
          }
        }
      }
    })
  }
}
