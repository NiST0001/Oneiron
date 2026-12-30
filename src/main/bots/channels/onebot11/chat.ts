import { readFile } from 'node:fs/promises'
import { downloadFile } from './download'
import { basename } from 'node:path'
import type { ChannelChatRequest } from '../../../../shared/bots'
import type { Account, IncomingText, ReplyPart } from '../adapter'
import type { OneBotSocket } from '../onebot/socket'
import { groupSettings } from '../settings'
import { messageParts, messageSegments, segments } from './messages'
import { imageContent } from './images'
import { blocked, forwarded, getMessage, inConversation, type Message } from './related'

export interface ChatResult { result: unknown; sent?: ReplyPart }
type Socket = Pick<OneBotSocket, 'call'>
type Person = { user_id: number; nickname: string; card?: string; remark?: string; role?: string }
const attachments = (message: Message) => messageSegments(message.message).filter(s => ['record', 'video', 'file'].includes(s.type))

export async function attachmentBytes(socket: Socket, file: string, signal: AbortSignal, urlHint?: string, wav = false) {
  const info = file ? await socket.call<{ url?: string; file?: string; base64?: string }>(wav ? 'get_record' : 'get_file',
    wav ? { file, out_format: 'wav' } : { file_id: file }, signal) : {}
  const data = info.base64 || (info.file?.startsWith('base64://') && info.file.slice(9))
  if (data) return Buffer.from(data, 'base64')
  const url = info.url || urlHint
  if (!url || !/^https?:\/\//i.test(url)) throw new Error('附件地址已失效')
  const response = await fetch(url, { signal })
  if (!response.ok) { await response.body?.cancel(); throw new Error(`附件下载失败 HTTP ${response.status}`) }
  return Buffer.from(await response.arrayBuffer())
}

export async function chatAction(socket: Socket, account: Account, current: IncomingText, request: ChannelChatRequest,
  signal: AbortSignal, active: () => boolean): Promise<ChatResult> {
  const { operation, messageId, userId = current.sender, emojiId } = request
  const group = current.kind === 'group'
  const target = { [group ? 'group_id' : 'user_id']: Number(current.conversation) }
  const check = () => {
    signal.throwIfAborted()
    if (!active()) throw new Error('渠道消息已结束')
  }
  const call = async <T>(action: string, params: object) => {
    check()
    const result = await socket.call<T>(action, params, signal)
    if (action.startsWith('get_')) check()
    return result
  }
  const get = async (id = messageId ?? current.id) => {
    if (!id) throw new Error('请指定消息编号')
    check()
    const row = await getMessage(socket, account, current, id, signal)
    check()
    return row
  }
  const sent = async (action: string, params: object, text: string) => {
    const data = await call<{ message_id: number | string }>(action, { ...target, ...params })
    if (data?.message_id == null) throw new Error('消息发送结果未确认，请查历史核实')
    const id = String(data.message_id)
    return { result: { messageId: id }, sent: { id, text } }
  }
  const member = (id: string) => {
    if (!/^[1-9]\d*$/.test(id) || blocked(account, id)) throw new Error('该联系人不可用')
    return Number(id)
  }
  const describe = (row: Message) => ({ messageId: String(row.message_id), time: row.time,
    sender: String(row.user_id ?? row.sender?.user_id), name: row.sender?.card || row.sender?.nickname,
    text: messageParts(row.message, account).text,
    attachments: attachments(row).map(({ type, data }, i) => ({ attachment: i + 1, type, name: data.name ?? data.file_name })) })
  check()
  if (['members', 'member', 'react', 'reactions'].includes(operation) && !group) throw new Error('仅支持群聊')
  switch (operation) {
    case 'send': {
      const { text, face, mention, file, media } = request
      if (!!file !== !!media || (!text?.trim() && face == null && !file && !mention)) throw new Error('请提供消息内容或媒体类型和本机文件')
      if (mention && !group) throw new Error('仅群聊可点名')
      if (messageId) await get(messageId)
      const message = await segments({ text, face, file: media === 'file' ? undefined : file, kind: media === 'file' ? undefined : media })
      if (file && media === 'file') message.push({ type: 'file', data: { name: basename(file), file: 'base64://' + await readFile(file, { encoding: 'base64', signal }) } })
      if (mention) message.unshift({ type: 'at', data: { qq: String(member(mention)) } })
      if (messageId) message.unshift({ type: 'reply', data: { id: messageId } })
      const body = [mention && '@' + mention, text, face != null && `[表情 ${face}]`, media && { record: '[语音]', video: '[视频]', file: '[文件]' }[media]].filter(Boolean).join(' ')
      return sent(group ? 'send_group_msg' : 'send_private_msg', { message }, body)
    }
    case 'forward': {
      const ids = request.messageIds ?? [messageId ?? current.id]
      if (!ids.length) throw new Error('请选择要转发的消息')
      for (const id of ids) await get(id)
      if (ids.length === 1) return sent(group ? 'forward_group_single_msg' : 'forward_friend_single_msg', { message_id: Number(ids[0]) }, '[转发]')
      return sent(group ? 'send_group_forward_msg' : 'send_private_forward_msg', {
        messages: ids.map(id => ({ type: 'node', data: { id } }))
      }, '[合并转发]')
    }
    case 'download': {
      const item = attachments(await get())[(request.attachment ?? 1) - 1]
      if (!item || !request.output) throw new Error('请指定有效的附件序号和本机新文件路径')
      if (group && item.type === 'record' && !groupSettings(account, current.conversation).audio) throw new Error('此群已关闭语音接收')
      const file = item.data.file_id || item.data.file || item.data.id
      const bytes = await attachmentBytes(socket, String(file ?? ''), signal, String(item.data.url ?? ''))
      check()
      await downloadFile(request.output, bytes, signal)
      return { result: { path: request.output, bytes: bytes.length } }
    }
    case 'recall': {
      if (!messageId) throw new Error('请指定自己发出的消息编号')
      const row = await get(messageId)
      if (String(row.user_id ?? row.sender?.user_id) !== account.appId) throw new Error('只能撤回本账号的消息')
      await call('delete_msg', { message_id: Number(messageId) })
      break
    }
    case 'poke':
      await call(group ? 'group_poke' : 'friend_poke', group ? { ...target, user_id: member(userId) } : target)
      break
    case 'react': case 'reactions': {
      if (messageId === 'quoted' && !current.quoteId) throw new Error('当前消息没有引用原消息')
      if (messageId && messageId === current.sender && messageId !== current.id && messageId !== current.quoteId) {
        throw new Error('messageId 填成了发言者 账号 ID；回应当前消息请省略 messageId')
      }
      const { message_id } = await get(messageId === 'quoted' ? current.quoteId : messageId)
      if (operation === 'reactions') {
        if (emojiId) {
          const { emoji_like_list } = await call<{ emoji_like_list: { user_id: string; nick_name: string }[] }>(
            'get_emoji_likes', { message_id, emoji_id: emojiId })
          const users = emoji_like_list.filter(user => !blocked(account, String(user.user_id)))
            .map(user => ({ user_id: String(user.user_id), nickname: user.nick_name }))
          return { result: [{ emojiId, count: users.length, users }] }
        }
        const rows = await call<{ emoji_id: string; count: number; users?: Person[] }[]>('get_msg_emoji_likes', { message_id })
        return { result: rows.map(({ emoji_id, count, users }) => ({ emojiId: String(emoji_id), count,
          users: users?.filter(user => !blocked(account, String(user.user_id))) })) }
      }
      if (!emojiId) throw new Error('请指定回应表情编号')
      await call('set_msg_emoji_like', { message_id, emoji_id: emojiId, set: !request.remove })
      return { result: { ok: true, operation, messageId: String(message_id), emojiId, removed: !!request.remove } }
    }
    case 'read':
      await call('mark_msg_as_read', messageId ? { message_id: (await get()).message_id } : target)
      break
    case 'message': {
      if (messageId === 'quoted' && !current.quoteId) throw new Error('当前消息没有引用原消息')
      const row = await get(messageId === 'quoted' ? current.quoteId : messageId)
      const { forwards } = messageParts(row.message, account)
      const images = () => !group || groupSettings(account, current.conversation).images
      const { lines, media } = await forwarded(socket, account, forwards, signal)
      check()
      if (request.attachment != null) {
        if (!images()) throw new Error('此群已关闭图片接收')
        const item = media[request.attachment - 1]
        if (!item) throw new Error('请重新查看合并转发并核对图片编号')
        const { bytes, mime } = await imageContent(item, signal, file => call('get_image', { file }))
        check()
        if (!images()) throw new Error('此群已关闭图片接收')
        return { result: { type: 'image', data: bytes.toString('base64'), mimeType: mime } }
      }
      return { result: { ...describe(row), ...(forwards.length && {
        forwarded: lines.length ? lines : ['[无可见转发内容]'], pictures: images() ? media.length : '此群已关闭图片接收'
      }) } }
    }
    case 'history': {
      if (messageId) await get(messageId)
      const page = await call<{ messages: Message[] }>(group ? 'get_group_msg_history' : 'get_friend_msg_history', {
        ...target, count: request.count ?? 20, ...(messageId && { message_id: Number(messageId) })
      })
      return { result: page.messages.filter(row => inConversation(row, account, current)).map(describe) }
    }
    case 'groups': {
      const rows = await call<{ group_id: number; group_name: string }[]>('get_group_list', {})
      return { result: rows.filter(row => !account.blocked?.some(p => p.kind === 'group' && p.id === String(row.group_id)))
        .map(row => ({ groupId: String(row.group_id), name: row.group_name })) }
    }
    case 'friends': case 'members': case 'member': case 'profile': {
      const rows = operation === 'friends' ? await call<Person[]>('get_friend_list', {})
        : operation === 'members' ? await call<Person[]>('get_group_member_list', target)
        : [await call<Person>(operation === 'member' ? 'get_group_member_info' : 'get_stranger_info',
          { ...(operation === 'member' && target), user_id: member(userId) })]
      return { result: rows.filter(row => !blocked(account, String(row.user_id))).map(row => ({
        userId: String(row.user_id), nickname: row.nickname, card: row.card, remark: row.remark, role: row.role
      })) }
    }
  }
  return { result: { ok: true, operation, messageId } }
}
