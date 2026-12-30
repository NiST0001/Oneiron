import { resolve } from 'node:path'
import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import type { ChannelOutreachRequest } from '../../../shared/desktop-protocol/bot-channels'

export const outreachGuidance = '需要主动联系好友或群时，用 oneiron_outreach 查询绑定账号和目标，再按授权发送，以消息编号为准。'

export function outreachTool(call: BotChannel) {
  return defineTool({
    name: ONEIRON_TOOLS.outreach, label: '查询渠道联系人与主动发送',
    description: 'Contact a single group via QQ official (provider qq), or friends/groups through OneBot 11, OneBot 12, Satori or Milky. For qq use groups for locally known groups, group OpenID as id, text or image/record/video; no friends or face. Group proactive permission is required. accounts lists bound account IDs and providers. Pass the exact provider from accounts for all other operations (onebot11 for OneBot 11, satori for Satori, milky for Milky, default onebot12 for OneBot 12). friends/groups require appId. send targets one recipient and requires appId, kind (user/group), id and text, face (numeric emoji ID, requires qq.face on OneBot 12), or a local file with media (image/record/video). Text is literal. Sends immediately, including during scheduled wakes. A message ID means accepted, not read. Do not repeat an uncertain send.',
    parameters: Type.Object({
      operation: Type.Union(['accounts', 'friends', 'groups', 'send'].map(op => Type.Literal(op))),
      provider: Type.Optional(Type.Union([Type.Literal('qq'), Type.Literal('onebot11'), Type.Literal('onebot12'), Type.Literal('satori'), Type.Literal('milky')])),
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
        if (input.provider === 'qq') {
          if (kind !== 'group' || !id?.trim() || face != null) throw new Error('请选择群 OpenID，使用文字或媒体发送')
        } else if (!kind || !id || !/^[1-9]\d*$/.test(id) || !Number.isSafeInteger(Number(id))) throw new Error('请选择好友或群并填写对应号码')
        if (!text?.trim() && face == null && !file) throw new Error('请输入消息或选择媒体')
        if (!!file !== !!media) throw new Error('请同时填写媒体类型和文件路径')
      }
      const request = { ...input, ...(file && { file: resolve(ctx.cwd, file) }) } as ChannelOutreachRequest
      const result = await call({ action: 'outreach', request }, signal)
      return { content: [{ type: 'text', text: JSON.stringify(result) }], details: {} }
    }
  })
}
