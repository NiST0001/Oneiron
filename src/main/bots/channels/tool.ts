import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export function blockSenderTool(call: BotChannel, current: () => string | undefined) {
  return defineTool({
    name: ONEIRON_TOOLS.blockSender, label: '拉黑当前发言者',
    description: 'In a group this only blocks the delivery trigger (trigger=true / replyTarget=true), never a chosen quote or another speaker. Only use when the intended person matches that trigger. Block this sender for this bot account when you judge their messages to be harassment, abuse or spam. This immediately stops this reply and ignores future messages from the sender. Other group members are unaffected. The owner can unblock them in Oneiron.',
    parameters: Type.Object({}),
    // Only the QQ action inherits the tool; omit it from the private chat prompt.
    prepareLoadout: () => ({ hiddenDeclarations: [ONEIRON_TOOLS.blockSender] }),
    async execute(_, _args, signal) {
      signal?.throwIfAborted()
      const turnId = current()
      if (!turnId) throw new Error('仅在回复渠道消息时可拉黑当前发言者')
      await call({ action: 'blockSender', turnId })
      return { content: [{ type: 'text', text: '已拉黑当前发言者。' }], details: {} }
    }
  })
}
