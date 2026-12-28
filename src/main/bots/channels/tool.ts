import { resolve } from 'node:path'
import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel, ChannelPictureRequest } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export function replyImageTool(call: BotChannel, current: () => string | undefined) {
  return defineTool({
    name: ONEIRON_TOOLS.replyImage, label: '向当前渠道对话回复图片、回看与收藏',
    description: 'Current OneBot 11 chat only. list recent pictures (30 newest, before=id for older, favorites=true for saved). view a listed id to inspect it. save an id to retain its original locally; forget removes the saved copy. send (default) posts one message with file/files (local paths), then id/ids in order and optional caption text. Market stickers use their original segment unless asImage=true. Never repeat uncertain sends.',
    parameters: Type.Object({
      operation: Type.Optional(Type.Union(['list', 'view', 'save', 'forget', 'send'].map(key => Type.Literal(key)))),
      favorites: Type.Optional(Type.Boolean()), before: Type.Optional(Type.Integer()), id: Type.Optional(Type.Integer()),
      ids: Type.Optional(Type.Array(Type.Integer())), asImage: Type.Optional(Type.Boolean()),
      file: Type.Optional(Type.String()), files: Type.Optional(Type.Array(Type.String())), text: Type.Optional(Type.String())
    }),
    prepareLoadout: () => ({ hiddenDeclarations: [ONEIRON_TOOLS.replyImage] }),
    async execute(_, input, signal, _update, ctx) {
      signal?.throwIfAborted()
      const turnId = current()
      if (!turnId) throw new Error('仅在回复 OneBot 11 消息时可发图')
      const request = { ...input, file: input.file && resolve(ctx.cwd, input.file),
        files: input.files?.map(file => resolve(ctx.cwd, file)) } as ChannelPictureRequest
      const receipt = await call({ action: 'replyImage', turnId, request }, signal)
      if (input.operation === 'view') return { content: [receipt as { type: 'image'; data: string; mimeType: string }], details: {} }
      return { content: [{ type: 'text', text: JSON.stringify(receipt) }], details: {} }
    }
  })
}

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
