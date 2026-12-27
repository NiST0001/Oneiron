import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import type { MemberRequest } from '../../../shared/desktop-protocol/bot-groups'

export const groupGuidance = `需要在群里发言时，先用 ${ONEIRON_TOOLS.group} list 核对群名和群内称呼，同名群用 ID 区分。read 查看记录，send 以自己身份发言。普通通知直接发送；需要回复才在正文 @成员。以发送回执为准，邀请后可用 read 核对实际回复。`

export function groupTool(call: BotChannel) {
  return defineTool({
    name: ONEIRON_TOOLS.group, label: '智能体群聊',
    description: 'list your groups and members. read by groupId returns the announcement and up to 80 messages in order; before/after are exclusive message seq cursors. send requires groupId and text, optionally quote a seq from that group. Posts as yourself. Only @handle or @everyone in text invites replies (may incur model charges); separate mentions with spaces. The receipt confirms delivery, not replies. Use read after the sent seq to see responses.',
    parameters: Type.Object({
      operation: Type.Union(['list', 'read', 'send'].map(op => Type.Literal(op))),
      groupId: Type.Optional(Type.String()), text: Type.Optional(Type.String()),
      before: Type.Optional(Type.Integer({ minimum: 1 })), after: Type.Optional(Type.Integer({ minimum: 0 })),
      quote: Type.Optional(Type.Integer({ minimum: 1 }))
    }),
    async execute(_, input, signal) {
      signal?.throwIfAborted()
      if (input.operation !== 'list' && !input.groupId) throw new Error('请先用 list 查询群聊 ID')
      if (input.operation === 'send' && !input.text?.trim()) throw new Error('请输入消息')
      const result = await call({ action: 'group', request: input as MemberRequest })
      if (result && typeof result === 'object' && 'error' in result) throw new Error(String(result.error))
      return { content: [{ type: 'text' as const, text: JSON.stringify(result) }], details: {} }
    }
  })
}
