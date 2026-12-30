import { readFile } from 'node:fs/promises'
import { downloadFile } from './download'
import { basename } from 'node:path'
import type { ChannelManageRequest } from '../../../../shared/bots'
import type { Account } from '../adapter'
import { groupSettings } from '../settings'
import { chatAction } from './chat'
import type { OneBotSocket } from '../onebot/socket'

// One catalogue drives tool discovery, parameter help and the wire projection.
// Local media always comes from top-level files, never from params.
const groupFiles = {
  get_group_root_files: 'group_id', get_group_files_by_folder: 'group_id folder_id',
  get_group_file_system_info: 'group_id', create_group_file_folder: 'group_id name parent_id?',
  rename_group_file: 'group_id file_id new_name current_parent_directory?',
  rename_group_file_folder: 'group_id folder_id new_folder_name',
  move_group_file: 'group_id file_id parent_directory target_directory',
  trans_group_file: 'group_id file_id', delete_group_file: 'group_id file_id',
  delete_group_file_folder: 'group_id folder_id', upload_group_file: 'group_id name? folder? upload_file? @file',
  get_group_file_url: 'group_id file_id busid?', download_group_file: 'group_id file_id busid? @output'
}

const todo = 'group_id message_id? message_seq?'
const albumLike = 'group_id album_id batch_id lloc?'
const groups = {
  get_group_list: 'no_cache?', get_group_info: 'group_id no_cache?', get_group_member_list: 'group_id no_cache?',
  get_group_member_info: 'group_id user_id no_cache?', get_group_at_all_remain: 'group_id',
  get_group_share_link: 'group_id need_short_url? additional_param?', get_group_shut_list: 'group_id',
  get_group_honor_info: 'group_id type?', get_group_signed_list: 'group_id', set_group_sign: 'group_id',
  set_group_remark: 'group_id remark', set_group_name: 'group_id group_name', set_group_portrait: 'group_id @file',
  set_group_card: 'group_id user_id card', set_group_special_title: 'group_id user_id special_title',
  set_group_admin: 'group_id user_id enable', set_group_ban: 'group_id user_id duration', set_group_whole_ban: 'group_id enable',
  set_group_kick: 'group_id user_id reject_add_request? reason?', set_group_kick_members: 'group_id user_id reject_add_request?',
  set_group_leave: 'group_id is_dismiss?', get_group_admin_settings: 'group_id',
  set_group_add_option: 'group_id add_type group_question? group_answer?',
  set_group_search: 'group_id no_finger_open? no_code_finger_open?',
  set_group_new_member_history_visibility: 'group_id visible',
  set_group_member_permissions: 'group_id allow_member_upload_album? allow_member_temporary_session? allow_member_create_group?',
  get_group_system_msg: '', get_group_ignore_add_request: '', set_group_add_request: 'flag approve reason?',
  _get_group_notice: 'group_id count?',
  _send_group_notice: 'group_id content pinned? send_to_new_members? is_show_edit_card? tip_window_type? confirm_required? @image?',
  _del_group_notice: 'group_id notice_id',
  get_essence_msg_list: 'group_id', set_essence_msg: 'group_id message_id', delete_essence_msg: 'group_id message_id',
  get_group_msg_history: 'group_id message_id? count?', get_friend_msg_history: 'user_id message_id? count?',
  delete_msg: 'group_id? user_id? message_id',
  get_group_todo_list: 'group_id', set_group_todo: todo, complete_group_todo: todo, cancel_group_todo: todo,
  get_qun_album_list: 'group_id', get_group_album_media_list: 'group_id album_id attach_info?',
  del_group_album_media: 'group_id album_id lloc', upload_image_to_qun_album: 'group_id album_id album_name? @file',
  set_group_album_media_like: albumLike, cancel_group_album_media_like: albumLike
}

const friends = {
  get_friend_list: 'no_cache?', get_friends_with_category: '', get_stranger_info: 'user_id no_cache?',
  nc_get_user_status: 'user_id', set_friend_remark: 'user_id remark', delete_friend: 'user_id block?',
  set_friend_add_request: 'flag approve remark?', get_doubt_friends_add_request: 'count?',
  set_doubt_friends_add_request: 'flag approve', get_profile_like: 'user_id? start? count?', send_like: 'user_id times?',
  get_login_info: '', set_qq_profile: 'nickname? personal_note? sex?', set_self_longnick: 'long_nick',
  set_qq_avatar: '@file', set_online_status: 'status ext_status? battery_status?',
  set_diy_online_status: 'face_id wording? face_type?'
}
const space = {
  get_qzone_msg_list: 'target_uin? pos? num?', get_qzone_msg_detail: 'tid target_uin? pos? num?',
  get_qzone_feeds: 'page? count?', send_qzone_msg: 'content ugc_right? target_uins? @images?',
  delete_qzone_msg: 'tid', comment_qzone: 'tid content target_uin? @images?',
  like_qzone: 'tid target_uin? abstime?', unlike_qzone: 'tid target_uin? abstime?',
  set_qzone_ban: 'user_id enable', set_qzone_msg_right: 'tid ugc_right target_uins?'
}

export const guestOperations: Record<string, string> = {
  ...space, get_friend_msg_history: groups.get_friend_msg_history, get_group_msg_history: groups.get_group_msg_history,
  get_login_info: friends.get_login_info, get_profile_like: friends.get_profile_like, send_like: friends.send_like,
  set_qq_profile: friends.set_qq_profile, set_self_longnick: friends.set_self_longnick, set_qq_avatar: friends.set_qq_avatar,
  set_online_status: friends.set_online_status, set_diy_online_status: friends.set_diy_online_status
}

export const operations: Record<string, string> = { ...groupFiles, ...groups, ...friends, ...space }

export async function manage(socket: Pick<OneBotSocket, 'call'>, account: Account, request: ChannelManageRequest, signal: AbortSignal) {
  const { operation, params = {}, files = [], output } = request
  if (!Object.hasOwn(operations, operation)) throw new Error('请选择支持的渠道操作')
  const fields = operations[operation].split(' ').filter(Boolean)
  const args: Record<string, unknown> = {}
  for (const field of fields) {
    if (field.startsWith('@')) continue
    const key = field.replace(/\?$/, '')
    if (params[key] != null) args[key] = params[key]
    else if (!field.endsWith('?')) throw new Error(`缺少参数 ${key}`)
  }
  for (const key of Object.keys(params)) if (!Object.hasOwn(args, key)) throw new Error(`请核对参数 ${key}：${operations[operation]}`)
  const media = fields.find(field => field.startsWith('@'))
  const download = media === '@output'
  if (download !== !!output) throw new Error('请核对下载路径 output')
  if (files.length && (!media || download || (media !== '@images?' && files.length !== 1))) throw new Error('请核对上传文件 files')
  if (media === '@file' && !files.length) throw new Error('请用 files 指定一个本机文件')
  if (files.length) {
    const sources = []
    for (const file of files) sources.push('base64://' + await readFile(file, { encoding: 'base64', signal }))
    if (media === '@images?') args.images = sources
    else if (media === '@image?') args.image = sources[0]
    else args.file = sources[0]
    if (operation === 'upload_group_file') args.name ??= basename(files[0])
  }
  signal.throwIfAborted()
  const room = String(args.group_id ?? '')
  const settings = groupSettings(account, room)
  const groupBlocked = () => account.blocked?.some(p => p.kind === 'group' && p.id === room)
  if (room && groupBlocked()) throw new Error('此群在账号黑名单中')
  if (['upload_group_file', '_send_group_notice', 'upload_image_to_qun_album'].includes(operation) &&
    (settings.mode === 'off' || settings.mode === 'silent')) throw new Error('此群已关闭发言')
  if (operation === 'get_group_msg_history' || operation === 'get_friend_msg_history' || (operation === 'delete_msg' && !room)) {
    const peer = String(args.user_id ?? '')
    if (!room && !peer) throw new Error('请指定 group_id 或 user_id')
    const active = () => {
      if (!room) return !account.blocked?.some(p => p.kind === 'user' && p.id === peer)
      const current = groupSettings(account, room)
      return !groupBlocked() && current.mode !== 'off' && current.proactiveRead
    }
    const messageId = args.message_id == null ? undefined : String(args.message_id)
    const result = await chatAction(socket, account, { kind: room ? 'group' : 'direct', sender: peer,
      conversation: room || peer, text: '', id: messageId ?? '' }, {
      operation: operation === 'delete_msg' ? 'recall' : 'history', messageId, count: args.count as number | undefined
    }, signal, active)
    return result.result
  }
  if (download && output) {
    const { url } = await socket.call<{ url: string }>('get_group_file_url', args, signal)
    signal.throwIfAborted()
    if (groupBlocked()) throw new Error('此群在账号黑名单中')
    const response = await fetch(url, { signal })
    if (!response.ok || !response.body) {
      await response.body?.cancel()
      throw new Error(`群文件下载失败 HTTP ${response.status}`)
    }
    await downloadFile(output, response.body, signal)
    return { output }
  }
  if (operation === 'delete_msg' || operation === 'set_essence_msg' || operation === 'delete_essence_msg') {
    if (args.user_id != null) throw new Error('请选择一个聊天')
    const { message_id } = args
    const message = await socket.call<{ group_id: number; message_id: number }>('get_msg', { message_id }, signal)
    if (String(message.group_id) !== String(args.group_id) || String(message.message_id) !== String(message_id)) {
      throw new Error('消息与所选群不匹配')
    }
    signal.throwIfAborted()
    if (groupBlocked()) throw new Error('此群在账号黑名单中')
    delete args.group_id
  }
  const result = await socket.call(operation, args, signal)
  return result ?? { operation, ok: true }
}
