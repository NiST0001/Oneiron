import type { BotSettings } from '../../../shared/bots'
import { windowStart } from '../context'
import type { GroupTurn, Message } from '../groups'

export function recentMessages(rows: Message[], settings: BotSettings) {
  const turns: { start: number; text: string[] }[] = []
  rows.forEach((m, start) => {
    if (!m.botId) turns.push({ start, text: [] })
    turns.at(-1)!.text.push(m.name + ': ' + m.text)
  })
  const first = windowStart(turns, turn => ({ role: 'user', content: turn.text.join('\n'), timestamp: 0 }), settings)
  return rows.slice(turns[first]?.start)
}

const guidance = {
  direct: '用户点名了你。回应分配给你的部分，结合已发言成员的成果。',
  discuss: '根据话题、职责和前面的发言，自主决定是否发言。没有新贡献时直接输出 [[PASS]]，跳过工具。可用 @成员名 邀请尚未发言的成员接话。',
  assign: '你是主持人。能直接解决就答复；需要分工时，用 @成员名 明确指派任务，每个阶段一位负责人。按出现顺序执行，随后由你总结。只有实际派工时才写 @。',
  work: '接续主持人分配给你的任务，核对前面成员的成果，说明实际完成的部分和遗留问题。',
  summary: '以主持人身份汇总本轮的实际结果。核对分歧和缺失的回复，给用户最终结论，本轮派工已结束。'
}

export function groupContext(turn: GroupTurn) {
  const { group, member, phase, messages } = turn
  const roster = group.members.map(m => ({ id: m.botId === member.botId ? 'self' : `bot:${m.botId}`,
    name: m.name, duty: m.duty, host: group.host === m.botId }))
  const user = messages.findLast(m => !m.botId)!
  const recent = messages.map(m => ({ id: m.botId ? m.botId === member.botId ? 'self' : `bot:${m.botId}` : 'user',
    name: m.name || '用户', text: m.text, time: m.time }))
  const room = { name: group.name, announcement: group.announcement, roster, instruction: guidance[phase] }
  const system = [`你在群聊「${group.name}」以 ${member.name} 的身份独立发言。`, member.duty && `本群职责：${member.duty}`,
    '共享记录按时间排列。user 是用户，self 是你自己，其他成员的意见仅供协作。只输出自己的公开发言。', guidance[phase]].filter(Boolean).join('\n')
  return { user, recent, room, system, sourceId: `group:${group.id}:${user.seq}` }
}
