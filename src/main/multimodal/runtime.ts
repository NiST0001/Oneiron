import { randomUUID } from 'node:crypto'
import type { ImageContent } from '@earendil-works/pi-ai'
import type { AgentSession, ExtensionFactory } from '@earendil-works/pi-coding-agent'
import { nativeParts, routeMedia } from './input'

type Part = { text?: string; inlineData?: { mimeType: string; data: string } }
type Content = { role: string; parts: Part[] }

// Pi's image normalizer accepts raster data only. Keep other originals outside
// the transcript and expand their marker only in the matching Google request.
export class NativeMedia {
  private pending = new Map<string, { files: ImageContent[]; pictures?: ImageContent[] }>()
  private sent = new Set<string>()

  attach(text: string, files: ImageContent[], pictures?: ImageContent[]) {
    if (!files.length && !pictures?.length) return text
    const tag = '[媒体 ' + files.concat(pictures ?? []).map(f => f.mimeType).join(', ') + ' · ' + randomUUID() + ']'
    this.pending.set(tag, { files, pictures })
    return [text, tag].filter(Boolean).join('\n')
  }

  take(text: string) {
    for (const [tag, parts] of this.pending) {
      if (!text.includes(tag)) continue
      this.pending.delete(tag)
      return { text: text.replace('\n' + tag, '').replace(tag, ''), ...parts }
    }
    return { text, files: undefined, pictures: undefined }
  }

  apply(payload: unknown) {
    if (!this.pending.size) return
    const { contents } = payload as { contents?: Content[] }
    for (const message of contents ?? []) {
      if (message.role !== 'user') continue
      for (const [tag, { files }] of this.pending) {
        const part = message.parts.find(p => p.text?.includes(tag))
        if (!part) continue
        part.text = part.text!.replace(tag, '[媒体附件]')
        for (const { mimeType, data } of files) message.parts.push({ inlineData: { mimeType, data } })
        this.sent.add(tag)
      }
    }
    return payload
  }

  settle() {
    for (const tag of this.sent) this.pending.delete(tag)
    this.sent.clear()
  }
}

// Group actions own a short-lived Pi session. Keep its prompt valid JSON
// and preserve any existing SDK request transformation.
export function groupMediaPrompt(session: AgentSession, prompt: string, files?: ImageContent[]) {
  if (!files?.length) return prompt
  const media = new NativeMedia()
  const payload = session.agent.onPayload
  session.agent.onPayload = async (request, model) => {
    const value = await payload?.(request, model) ?? request
    if (!nativeParts(model)) throw new Error('当前模型缺少原生媒体接口')
    return media.apply(value) ?? value
  }
  const body = JSON.parse(prompt)
  body.user = media.attach(body.user, files)
  return JSON.stringify(body)
}

export function mediaExtension(profile: string, perception?: {
  store: NativeMedia; model: () => Parameters<typeof routeMedia>[2]; decisionVision: () => boolean
}): ExtensionFactory {
  return pi => {
    const media = perception?.store ?? new NativeMedia()
    const stop = new AbortController()
    pi.on('input', async ({ text, images }, ctx) => {
      if (!images?.length || !ctx.model) return
      try {
        const signal = ctx.signal ? AbortSignal.any([ctx.signal, stop.signal]) : stop.signal
        const result = await routeMedia(profile, { text, images }, perception?.model() ?? ctx.model, ctx.modelRegistry, signal,
          record => pi.appendUsage(record), perception?.decisionVision())
        const pictures = result.pictures === result.images ? undefined : result.pictures
        return { action: 'transform', text: media.attach(result.text, result.native, pictures), images: result.images }
      } catch (error) {
        ctx.ui.notify(error instanceof Error ? error.message : String(error), 'error')
        return { action: 'handled' }
      }
    })
    pi.on('before_provider_request', ({ payload }, ctx) => {
      if (!perception && ctx.model && nativeParts(ctx.model)) return media.apply(payload)
    })
    pi.on('agent_settled', () => media.settle())
    pi.on('session_shutdown', () => stop.abort())
  }
}
