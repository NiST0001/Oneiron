import { createAssistantMessageEventStream, contentText, type AssistantMessage } from '@earendil-works/pi-ai'
import type { AgentSession, ExtensionContext, ExtensionAPI } from '@earendil-works/pi-coding-agent'
import { emptyUsage, type SubagentResult } from '../../agent/subagents'
import { pauseReply, replyLines } from '../channels/replies'
import type { BotTurn } from './turn'

export function privateReplies(session: () => AgentSession, cognitive: boolean, current: () => BotTurn) {
  const splitReplies = new WeakSet<AssistantMessage>()

  // Pi has accepted the user message by agent_start. Finish its loop locally
  // without a provider request, tool calls, or a cancellation receipt.
  function bindPrivateStream(agent: Pick<AgentSession['agent'], 'streamFunction'>) {
    if (!cognitive) return
    const stream = agent.streamFunction
    agent.streamFunction = (model, context, options) => {
      if (!current().endTurn) return stream(model, context, options)
      const local = createAssistantMessageEventStream()
      const message: AssistantMessage & { oneironEndTurn: true } = { role: 'assistant', oneironEndTurn: true,
        api: model.api, provider: model.provider, model: model.id, timestamp: Date.now(), content: [], stopReason: 'stop', usage: emptyUsage() }
      if (options?.signal?.aborted) local.push({ type: 'error', reason: 'aborted', error: { ...message, stopReason: 'aborted' } })
      else local.push({ type: 'done', reason: 'stop', message })
      return local
    }
  }

  function attach(pi: ExtensionAPI, acting: () => boolean, activeSignal: () => AbortSignal | undefined,
    report: (ctx: ExtensionContext, error: unknown) => Promise<void>) {
    function publish(text: string, author: NonNullable<SubagentResult['answeredBy']>, source: string) {
      const action = session()
      const message: AssistantMessage = { role: 'assistant', ...author, timestamp: Date.now(),
        content: [{ type: 'text', text }], stopReason: 'stop', usage: emptyUsage() }
      if (source === 'oneiron-bot-reply') splitReplies.add(message)
      const entryId = action.sessionManager.appendMessage(message)
      action.agent.state.messages = [...action.agent.state.messages, message]
      pi.appendEntry(source, { entryId })
      return entryId
    }

    // Replace the SDK final before persistence. Only its first bubble owns model usage.
    const tails = new WeakMap<AssistantMessage, ReturnType<typeof replyLines>>()
    pi.on('message_end', ({ message }) => {
      if (!acting() || message.role !== 'assistant') return
      const interrupted = ['length', 'aborted', 'error'].includes(message.stopReason)
      if (!interrupted && message.stopReason !== 'stop') return
      const text = contentText(message.content, '')
      if (!text.includes(interrupted ? '[[N' : '[[NEXT') && !(cognitive && text.trim() === '[[PASS]]')) return
      const [first, ...tail] = replyLines(text, interrupted)
      if (first?.text === text) return
      if (!interrupted && tail.length) tails.set(message, tail)
      const content = message.content.filter(part => part.type !== 'text')
      return { message: { ...message, content: first ? [...content, { type: 'text' as const, text: first.text }] : content } }
    })
    pi.on('turn_end', async ({ message }, ctx) => {
      const signal = activeSignal()
      if (message.role !== 'assistant' || !signal) return
      const tail = tails.get(message)
      if (!tail) return
      tails.delete(message)
      const { api, model, provider } = message
      const resume = current().pauseWork()
      try {
        for (const line of tail) {
          if (line.pause) await pauseReply(line.pause, signal)
          if (signal.aborted) break
          publish(line.text, { api, model, provider }, 'oneiron-bot-reply')
        }
      } catch (error) { if (!signal.aborted) await report(ctx, error) }
      finally { resume?.() }
    })
    return publish
  }

  return { splitReplies, bindPrivateStream, attach }
}
