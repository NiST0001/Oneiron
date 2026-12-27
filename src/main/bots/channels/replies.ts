import { setTimeout as delay } from 'node:timers/promises'
import { DeliveryError, type IncomingText, type ReplyLine, type ReplyPart, type TextAdapter } from './adapter'

export const replyGuidance = '可一次写完整组回复，自主决定发一条或多条。分条时在两条正文之间单独写一行 [[NEXT:1.5]]，数字为发下一条前等待的秒数，可用小数或 0。普通换行保留在同一条内。按聊天节奏选择短暂停顿，完整段落、代码和链接保持连贯。'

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
      return
    }
    // Four spaces or a tab introduce an indented code block.
    if (/^(?: {4}| {0,3}\t)/.test(line)) return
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
        if (boundary !== undefined) {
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

export async function pauseReply(ms: number, signal: AbortSignal, expires?: number) {
  const until = Math.min(Date.now() + ms, expires ?? Infinity)
  while (Date.now() < until) await delay(Math.min(until - Date.now(), 2_147_483_647), undefined, { signal })
}

export async function sendReplies(adapter: TextAdapter, message: IncomingText, lines: ReplyLine[],
  signal: AbortSignal, active: () => boolean): ReturnType<TextAdapter['reply']> {
  if (lines.length === 1) return adapter.reply(message, lines[0]!.text, signal, active)
  if (adapter.replyMany) return adapter.replyMany(message, lines, signal, active)
  const sent: string[] = [], parts: ReplyPart[] = []
  try {
    for (const line of lines) {
      if (line.pause) await pauseReply(line.pause, signal, message.expiresAt)
      if (!active()) throw new DeliveryError('cancelled')
      const result = await adapter.reply(message, line.text, signal, active)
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
    throw new DeliveryError(partial?.message ?? 'send', sent.join('\n'), parts)
  }
  return { sent: sent.join('\n'), parts }
}
