import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export function avatarTool(call: BotChannel) {
  const position = Type.Optional(Type.Integer({ minimum: 0, maximum: 100 }))
  return defineTool({
    name: ONEIRON_TOOLS.avatar, label: '更换自己的头像',
    description: 'Change your own Oneiron avatar everywhere, including group messages. set: give a local image path. The first frame is cropped to a square and saved as a 160px PNG. x and y position the crop across the available space, 0 left/top, 50 center (default), 100 right/bottom. zoom is percent (100–800, default 100). remove restores the default initial. Group icons and other members stay unchanged.',
    parameters: Type.Object({
      operation: Type.Union([Type.Literal('set'), Type.Literal('remove')]),
      path: Type.Optional(Type.String()), x: position, y: position,
      zoom: Type.Optional(Type.Integer({ minimum: 100, maximum: 800 }))
    }),
    async execute(_, { operation, path, x = 50, y = 50, zoom = 100 }, signal) {
      signal?.throwIfAborted()
      if (operation === 'set' && !path?.trim()) throw new Error('请提供本机头像图片路径')
      await call({ action: 'avatar', image: operation === 'set' ? { path: path!, x, y, zoom } : null })
      const text = operation === 'set' ? '已更换自己的头像。' : '已恢复默认头像。'
      return { content: [{ type: 'text', text }], details: {} }
    }
  })
}
