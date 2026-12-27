import { resolve } from 'node:path'
import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import type { QQOutreachRequest } from '../../../shared/desktop-protocol/bot-channels'

export const outreachGuidance = '需要主动联系好友或群时，用 oneiron_outreach 查询绑定账号和目标，再按授权发送，以消息编号为准。'

export function outreachTool(call: BotChannel) {
  return defineTool({
    name: ONEIRON_TOOLS.outreach, label: 'OneBot 12 / Satori 查询好友、群聊与主动发送',
    description: 'Contact friends or groups through OneBot 12 or Satori. accounts lists bound account IDs and providers. Pass the exact provider from accounts for all other operations (llbot for Satori, default napcat for OneBot 12). friends/groups require appId. send targets one recipient and requires appId, kind (user/group), id and text, face (numeric emoji ID, requires qq.face on OneBot 12), or a local file with media (image/record/video). Text is literal. Sends immediately, including during scheduled wakes. A message ID means accepted, not read. Do not repeat an uncertain send.',
    parameters: Type.Object({
      operation: Type.Union(['accounts', 'friends', 'groups', 'send'].map(op => Type.Literal(op))),
      provider: Type.Optional(Type.Union([Type.Literal('napcat'), Type.Literal('llbot')])),
      appId: Type.Optional(Type.String()), kind: Type.Optional(Type.Union([Type.Literal('user'), Type.Literal('group')])),
      id: Type.Optional(Type.String()), text: Type.Optional(Type.String()), face: Type.Optional(Type.Integer({ minimum: 0 })),
      media: Type.Optional(Type.Union(['image', 'record', 'video'].map(kind => Type.Literal(kind)))),
      file: Type.Optional(Type.String())
    }),
    async execute(_, input, signal, _update, ctx) {
      signal?.throwIfAborted()
      const { operation, appId, kind, id, text, face, file, media } = input
      if (operation !== 'accounts' && !appId) throw new Error('请先用 accounts 查询机器人账号')
      if (operation === 'send') {
        if (!kind || !id || !/^[1-9]\d*$/.test(id) || !Number.isSafeInteger(Number(id))) throw new Error('请选择好友或群并填写对应号码')
        if (!text?.trim() && face == null && !file) throw new Error('请输入消息或选择媒体')
        if (!!file !== !!media) throw new Error('请同时填写媒体类型和文件路径')
      }
      const request = { ...input, ...(file && { file: resolve(ctx.cwd, file) }) } as QQOutreachRequest
      const result = await call({ action: 'napcat', request })
      return { content: [{ type: 'text', text: JSON.stringify(result) }], details: {} }
    }
  })
}
