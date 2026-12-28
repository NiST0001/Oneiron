import type { OneBotSocket } from '../onebot/socket'
import { imageContent } from './images'

export type FavoriteAction =
  | { operation: 'qqList' | 'qqDetails'; count?: number }
  | { operation: 'qqSave'; bytes: Buffer }
  | { operation: 'qqDelete' | 'qqPin' | 'qqRename'; emojiId: string; description?: string }

export async function favorite(socket: OneBotSocket, request: FavoriteAction, signal: AbortSignal) {
  switch (request.operation) {
    case 'qqList': {
      const ids = await socket.call<string[]>('fetch_custom_face', { count: request.count ?? 30, return_type: 'id' }, signal)
      return { emojiIds: ids.map(String) }
    }
    case 'qqDetails': {
      const rows = await socket.call<{ emoji_id: string; desc?: string }[]>('fetch_custom_face_detail', { count: request.count ?? 30 }, signal)
      return { stickers: rows.map(row => ({ emojiId: String(row.emoji_id), description: row.desc })) }
    }
    case 'qqSave': {
      const result = await socket.call<{ emoji_id: string }>('add_custom_face', { file: 'base64://' + request.bytes.toString('base64') }, signal)
      if (!result?.emoji_id) throw new Error('QQ 未返回收藏编号，请先查询 QQ 收藏核实')
      return { savedTo: 'QQ', emojiId: String(result.emoji_id) }
    }
    default: {
      const action = { qqPin: 'move_custom_face_to_front', qqDelete: 'delete_custom_face', qqRename: 'modify_custom_face' }[request.operation]
      const params = { emoji_id: request.emojiId, ...(request.operation === 'qqRename' && { desc: request.description }) }
      await socket.call(action, params, signal)
      return { operation: request.operation, emojiId: request.emojiId, ok: true }
    }
  }
}

export async function favoriteImage(socket: OneBotSocket, emojiId: string, signal: AbortSignal) {
  const urls = await socket.call<string[]>('fetch_custom_face', { count: Number.MAX_SAFE_INTEGER, return_type: 'url' }, signal)
  const url = urls.find(value => value.split('/').at(-2) === emojiId)
  if (!url) throw new Error('QQ 收藏中未找到该表情')
  return imageContent({ url, name: '', mime: 'image/jpeg' }, signal, file => socket.call('get_image', { file }, signal))
}
