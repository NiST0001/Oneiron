import type { IncomingText } from '../adapter'

const names = new Map(Object.entries({
  group_msg_emoji_like: '添加表情回应', group_increase: '加入群聊', group_decrease: '退出群聊', group_recall: '群消息撤回', friend_recall: '私聊消息撤回',
  group_ban: '禁言', group_admin: '设为管理员', group_card: '群名片变更', essence: '设为精华',
  group_upload: '上传群文件', friend_add: '已添加好友', friend: '好友申请', group: '入群申请',
  group_name: '群名变更', title: '群头衔变更', poke: '戳一戳', profile_like: '名片点赞'
}))

export function channelEvent(data: any): IncomingText | undefined {
  const type = data.post_type === 'request' ? data.request_type : data.notice_type === 'notify' ? data.sub_type : data.notice_type
  const sender = String(data.user_id ?? data.operator_id ?? '')
  const room = String(data.group_id || '')
  let label = names.get(type)
  if (!label || !sender) return
  switch (data.sub_type) {
    case 'kick': case 'kick_me': label = '被移出群聊'; break
    case 'lift_ban': label = '解除禁言'; break
    case 'unset': label = '取消管理员'; break
    case 'delete': label = '移除精华'; break
    case 'invite': if (type === 'group') label = '入群邀请'; break
  }
  const reaction = type === 'group_msg_emoji_like'
  const likes = reaction && Array.isArray(data.likes) ? data.likes.map((item: { emoji_id: string; count: number }) =>
    ({ emojiId: String(item.emoji_id), count: item.count })) : undefined
  if (reaction && data.sub_type === 'remove') label = '取消表情回应'
  const notice = { type, ...(reaction && { likes, messageSeq: data.message_seq }), subType: data.sub_type, messageId: data.message_id, operator: data.operator_id,
    inviter: data.invitor_id, target: data.target_id, duration: data.duration, flag: data.flag, comment: data.comment,
    card: data.card_new, title: data.title, name: data.name_new, file: data.file?.name, fileId: data.file?.id }
  const text = [label, likes?.map((item: { emojiId: string }) => item.emojiId).join('、'), data.message_id && `消息 ${data.message_id}`, data.operator_id && `操作人 ${data.operator_id}`,
    data.duration && `${data.duration} 秒`, data.comment, data.card_new, data.name_new, data.file?.name].filter(Boolean).join(' · ')
  const timestamp = Number.isFinite(data.time) ? data.time * 1000 : Date.now()
  return { kind: room ? 'group' : 'direct', conversation: room || sender, sender, timestamp, text, notice,
    id: String(data.message_id ?? data.flag ?? timestamp) }
}
