import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export const channelReadGuidance = `查看外部群聊时，用 ${ONEIRON_TOOLS.channelRead} list 找到账号和群，再按需读本机记录。unread 从最早未读开始并推进阅读位置，查阅旧消息用 recent、search 或 context。`

export function channelReadTool(call: BotChannel) {
  const operations = ['list', 'recent', 'search', 'context', 'unread', 'members'] as const
  return defineTool({
    name: ONEIRON_TOOLS.channelRead, label: '读取外部群聊记录',
    description: 'Read locally recorded external group messages. list shows groups. For every other operation copy provider, appId and room from list. recent reads latest messages; search requires query. For older recent/search pages, set seq to the first returned seq. context uses a local seq from the results, including quote.seq, not a platform message ID. An empty quote.sender denotes the bot; unread reads oldest unread first and advances the local cursor; members lists known speakers. No live fetch or sending.',
    parameters: Type.Object({
      operation: Type.Union(operations.map(op => Type.Literal(op))),
      provider: Type.Optional(Type.String()), appId: Type.Optional(Type.String()), room: Type.Optional(Type.String()),
      query: Type.Optional(Type.String()), seq: Type.Optional(Type.Integer({ minimum: 1 })),
      limit: Type.Optional(Type.Integer({ minimum: 1 }))
    }),
    async execute(_, request, signal) {
      signal?.throwIfAborted()
      const { operation, provider, appId, room, query, seq } = request
      if (operation !== 'list' && (!provider || !appId || !room)) throw new Error('请先用 list 查询渠道、账号和群')
      if (operation === 'search' && !query?.trim()) throw new Error('请输入搜索词')
      if (operation === 'context' && !seq) throw new Error('请提供本机消息序号 seq')
      const result = await call({ action: 'channelRead', request })
      return { content: [{ type: 'text', text: JSON.stringify(result) }], details: {} }
    }
  })
}
