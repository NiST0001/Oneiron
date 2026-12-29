import { setTimeout as delay } from 'node:timers/promises'
import { DeliveryError, type IncomingText, type ReplyLine, type ReplyPart, type TextAdapter } from './adapter'

export const replyGuidance = '可自主分条，条间独占一行写 [[NEXT:1.5]]，数字为等待秒数，支持小数或 0。普通换行不分条，保持代码和链接完整。'

// A fence closes only with the same character and at least the opening width.
function replySyntax() {
  let fence = ''
  return (raw: string, complete: boolean, interrupted = false) => {
    const line = raw.replace(/\r$/, '')
    const run = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line)
    if (fence || run) {
      if (complete && run) {
        const marks = run[1]!, rest = run[2]!
        if (fence) {
          if (marks.startsWith(fence) && !rest.trim()) fence = ''
        } else if (marks[0] === '~' || !rest.includes('`')) fence = marks
      }
      return 'code'
    }
    // Four spaces or a tab introduce an indented code block.
    if (/^(?: {4}| {0,3}\t)/.test(line)) return 'code'
    const token = line.trim()
    const match = /^\[\[NEXT(?::(\d+(?:\.\d+)?|\.\d+))?\]\]$/.exec(token)
    if (match) return complete ? Number(match[1] ?? 0) : 'pending'
    if (!complete && ('[[NEXT]]'.startsWith(token) || /^\[\[NEXT:\d*(?:\.\d*)?\]?$/.test(token))) return 'pending'
    if (interrupted && /^\[\[(?:N|NE|NEX|NEXT(?::\d*(?:\.\d*)?)?\]?)$/.test(token)) return 0
  }
}

// A delta boundary is not a line ending. Show fence lines immediately, but
// keep their text until the newline so a closing fence can span deltas.
export function replyPreview() {
  const syntax = replySyntax()
  let pending = '', fenceLine = '', atStart = true, done = false
  return (delta: string) => {
    if (done) return ''
    const text = pending + delta
    pending = ''
    let offset = 0
    while (offset < text.length) {
      const end = text.indexOf('\n', offset)
      if (atStart || fenceLine) {
        const line = fenceLine + text.slice(offset, end < 0 ? undefined : end)
        const boundary = syntax(line, end >= 0)
        if (boundary !== undefined && boundary !== 'code') {
          if (boundary === 'pending') pending = line
          else done = true
          return text.slice(0, offset)
        }
        fenceLine = end < 0 && /^ {0,3}(?:[`~]|$)/.test(line) ? line : ''
      }
      atStart = end >= 0
      if (end < 0) break
      offset = end + 1
    }
    return text
  }
}

export function replyLines(answer: string, interrupted = false): ReplyLine[] {
  const syntax = replySyntax()
  const lines: ReplyLine[] = []
  let start = 0, pause = 0
  const add = (text: string) => {
    if (text.trim() && text.trim() !== '[[PASS]]') lines.push({ text, pause: lines.length ? pause : 0 })
  }
  for (let offset = 0; offset < answer.length;) {
    const end = answer.indexOf('\n', offset)
    const seconds = syntax(answer.slice(offset, end < 0 ? undefined : end), true, interrupted && end < 0)
    if (typeof seconds === 'number') {
      add(answer.slice(start, offset).replace(/\r?\n$/, ''))
      if (interrupted) return lines
      start = end < 0 ? answer.length : end + 1
      const ms = Math.round(seconds * 1000)
      pause = Number.isSafeInteger(ms) && ms > 0 ? ms : 0
    }
    if (end < 0) break
    offset = end + 1
  }
  add(answer.slice(start))
  return lines
}

// Read only leading group directives, including a marker adjacent to its body.
// External models sometimes attach NEXT to prose or localize the punctuation.
// Normalize only control tokens outside code; the existing splitter owns timing.
function channelBoundaries(answer: string) {
  if (!/next/i.test(answer)) return answer
  const syntax = replySyntax()
  const marker = /(`+)[^\n]*?\1(?!`)|\\\[\[|\[\[\s*next\s*(?:[:：]\s*(\d+(?:\.\d+)?|\.\d+)\s*(?:s|秒)?)?\s*\]\](?!\()/gi
  return answer.replace(/[^\n]+/g, line => {
    if (syntax(line, true) === 'code' || !/\[\[\s*next/i.test(line)) return line
    // A standalone malformed delay is still a boundary, never public text.
    if (/^\s*\[\[\s*next\s*[:：][^\[\]]*\]\]\s*$/i.test(line) && !line.match(marker)) return '[[NEXT]]'
    return line.replace(marker, (token, code, seconds, index) => {
      if (code || token.startsWith('\\')) return token
      const before = line.slice(0, index).trim() ? '\n' : ''
      const after = line.slice(index + token.length).trim() ? '\n' : ''
      return before + '[[NEXT:' + (seconds ?? 0) + ']]' + after
    })
  })
}

export function channelReplyLines(answer: string) {
  return replyLines(channelBoundaries(answer))
}

// A single tool call has one receipt, even when its caption contains separators.
export function singlePost<T extends { text?: string }>(request: T): T {
  if (!request.text || !/\[\[\s*next/i.test(request.text)) return request
  const text = channelReplyLines(request.text).map(line => line.text).join('\n')
  return { ...request, text }
}

export function groupReplyLines(answer: string, initial?: number | null) {
  let quoteSeq = initial
  const lines: ReplyLine[] = []
  for (const line of channelReplyLines(answer)) {
    const directive = /^(?:[ \t]*\r?\n)* {0,3}\[\[QUOTE:([^\]\r\n]*)\]\](?:[ \t]*\r?\n|[ \t]*)/i
    let header
    while ((header = directive.exec(line.text))) {
      const value = header[1]!.trim()
      quoteSeq = /^\d+$/.test(value) ? Number(value) : null
      line.text = line.text.slice(header[0].length)
    }
    if (!line.text.trim() || line.text.trim() === '[[PASS]]') continue
    if (quoteSeq !== undefined) line.quoteSeq = quoteSeq
    if (!lines.length) line.pause = 0
    lines.push(line)
  }
  return lines
}

export async function pauseReply(ms: number, signal: AbortSignal, expires?: number) {
  const until = Math.min(Date.now() + ms, expires ?? Infinity)
  while (Date.now() < until) await delay(Math.min(until - Date.now(), 2_147_483_647), undefined, { signal })
}

export async function sendReplies(adapter: TextAdapter, message: IncomingText, lines: ReplyLine[],
  signal: AbortSignal, active: () => boolean, resolveQuote?: (line: ReplyLine) => string | undefined): ReturnType<TextAdapter['reply']> {
  const send = (line: ReplyLine) => {
    const quote = resolveQuote?.(line)
    return quote === undefined ? adapter.reply(message, line.text, signal, active)
      : adapter.reply(message, line.text, signal, active, quote)
  }
  if (lines.length === 1) return send(lines[0]!)
  if (adapter.replyMany) return adapter.replyMany(message, lines, signal, active)
  const sent: string[] = [], parts: ReplyPart[] = []
  try {
    for (const line of lines) {
      if (line.pause) await pauseReply(line.pause, signal, message.expiresAt)
      if (!active()) throw new DeliveryError('cancelled')
      const result = await send(line)
      if (!active() && !result?.sent && !result?.parts?.length && !result?.messageId) throw new DeliveryError('cancelled')
      const text = result?.sent ?? line.text
      if (text) sent.push(text)
      if (result?.parts) parts.push(...result.parts)
      else if (result?.messageId) parts.push({ id: result.messageId, text })
    }
  } catch (error) {
    const partial = error instanceof DeliveryError ? error : undefined
    if (partial?.sent) sent.push(partial.sent)
    if (partial?.parts) parts.push(...partial.parts)
    const reason = partial?.message ?? (error instanceof Error && /^OneBot 11 API -?\d+( NERONET_[A-Z0-9_]+)?$/.test(error.message) ? error.message : 'send')
    throw new DeliveryError(`${reason} (${sent.length + 1}/${lines.length})`, sent.join('\n'), parts)
  }
  return { sent: sent.join('\n'), parts }
}
