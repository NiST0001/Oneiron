import type { OneBotSocket } from '../onebot/socket'
import { imageContent } from './images'

export type FavoriteAction =
  | { operation: 'stickerList' | 'stickerDetails'; count?: number }
  | { operation: 'stickerSave'; bytes: Buffer }
  | { operation: 'stickerDelete' | 'stickerPin' | 'stickerRename'; emojiId: string; description?: string }

export async function favorite(socket: OneBotSocket, request: FavoriteAction, signal: AbortSignal) {
  switch (request.operation) {
    case 'stickerList': {
      const ids = await socket.call<string[]>('fetch_custom_face', { count: request.count ?? 30, return_type: 'id' }, signal)
      return { emojiIds: ids.map(String) }
    }
    case 'stickerDetails': {
      const rows = await socket.call<{ emoji_id: string; desc?: string }[]>('fetch_custom_face_detail', { count: request.count ?? 30 }, signal)
      return { stickers: rows.map(row => ({ emojiId: String(row.emoji_id), description: row.desc })) }
    }
    case 'stickerSave': {
      const result = await socket.call<{ emoji_id: string }>('add_custom_face', { file: 'base64://' + request.bytes.toString('base64') }, signal)
      if (!result?.emoji_id) throw new Error('服务端未返回收藏编号，请先查询 账号收藏核实')
      return { savedTo: 'account', emojiId: String(result.emoji_id) }
    }
    default: {
      const action = { stickerPin: 'move_custom_face_to_front', stickerDelete: 'delete_custom_face', stickerRename: 'modify_custom_face' }[request.operation]
      const params = { emoji_id: request.emojiId, ...(request.operation === 'stickerRename' && { desc: request.description }) }
      await socket.call(action, params, signal)
      return { operation: request.operation, emojiId: request.emojiId, ok: true }
    }
  }
}

export async function favoriteImage(socket: OneBotSocket, emojiId: string, signal: AbortSignal) {
  const urls = await socket.call<string[]>('fetch_custom_face', { count: Number.MAX_SAFE_INTEGER, return_type: 'url' }, signal)
  const url = urls.find(value => value.split('/').at(-2) === emojiId)
  if (!url) throw new Error('账号收藏中未找到该表情')
  return imageContent({ url, name: '', mime: 'image/jpeg' }, signal, file => socket.call('get_image', { file }, signal))
}
