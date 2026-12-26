import type { BotSettings } from '../../../shared/bots'
import { windowStart } from '../context'
import type { GroupTurn, Message } from '../groups'
import { attachmentText, estimateGroupImages, groupImages, prepareReferences } from './attachments'

// Only the current user row carries reference bodies across the member pipe.
// Keep the transcript and the original prompt used for activity labels intact.
export async function prepareMessages(rows: Message[]): Promise<Message[]> {
  const index = rows.findLastIndex(m => !m.botId)
  const current = rows[index]
  if (!current?.attachments?.length) return rows
  const attachments = await prepareReferences(current.attachments)
  if (attachments === current.attachments) return rows
  const prepared = rows.slice()
  prepared[index] = { ...current, attachments }
  return prepared
}

function messageText({ text, quote, attachments }: Message, current: boolean) {
  if (!quote && !attachments?.length) return text
  return [quote && `引用 #${quote.seq} ${quote.name || '用户'}：${quote.text}`, text,
    attachments && attachmentText(attachments, current)].filter(Boolean).join('\n\n')
}

export function recentMessages(rows: Message[], settings: BotSettings) {
  const current = rows.findLast(m => !m.botId)
  const turns: { start: number; text: string[] }[] = []
  rows.forEach((m, start) => {
    if (!m.botId) turns.push({ start, text: [] })
    turns.at(-1)!.text.push(m.name + ': ' + messageText(m, m === current))
  })
  const first = windowStart(turns, turn => ({ role: 'user', timestamp: 0, content: [
    { type: 'text', text: turn.text.join('\n') },
    ...(rows[turn.start] === current ? estimateGroupImages(current?.attachments) : [])
  ] }), settings)
  return rows.slice(turns[first]?.start)
}

export const CONTINUE = '[[CONTINUE]]'

const guidance = {
  direct: '用户点名了你。回应分配给你的部分，结合已发言成员的成果。',
  discuss: '根据话题、职责和前面的发言，自主决定是否发言。没有新贡献时直接输出 [[PASS]]，跳过工具。可用 @成员名 邀请尚未发言的成员接话。',
  assign: '你是主持人。能直接解决就答复；需要分工时，用 @成员名 明确指派任务，每个阶段一位负责人。按出现顺序执行，随后由你总结。只有实际派工时才写 @。',
  work: '接续主持人分配给你的任务，核对前面成员的成果，说明实际完成的部分和遗留问题。',
  summary: '以主持人身份汇总本轮的实际结果。核对分歧和缺失的回复，给用户最终结论，本轮派工已结束。'
}

export async function groupContext(turn: GroupTurn) {
  const { group, member, phase } = turn
  const messages = await prepareMessages(turn.messages)
  const roster = group.members.map(m => ({ id: m.botId === member.botId ? 'self' : `bot:${m.botId}`,
    name: m.name, duty: m.duty, host: group.host === m.botId }))
  const currentIndex = messages.findLastIndex(m => !m.botId)
  const current = messages[currentIndex]!
  const user = { ...current, text: messageText(current, true) }
  const images = await groupImages(current.attachments)
  const recent = messages.map(m => ({ id: m.botId ? m.botId === member.botId ? 'self' : `bot:${m.botId}` : 'user',
    name: m.name || '用户', text: m === current ? user.text : messageText(m, false), time: m.time }))
  let instruction = (turn.round ?? 1) > 1
    ? `${guidance[phase]}\n第 ${turn.round} 轮互评：结合前面成员的发言，核对依据和分歧，提出具体修正或补充，避免重复。`
    : guidance[phase]
  if (phase === 'discuss' && (group.rounds === 0 || (turn.round ?? 1) < (group.rounds ?? 1))) {
    instruction += `\n本轮默认结束讨论。仅当还有具体未解决的分歧或任务需要下一轮协作时，在发言开头写 ${CONTINUE}，接着说明待解决的问题。已有结论时直接答复。`
  }
  const room = { name: group.name, announcement: group.announcement, roster, instruction }
  const system = [`你在群聊「${group.name}」以 ${member.name} 的身份独立发言。`, member.duty && `本群职责：${member.duty}`,
    '共享记录按时间排列。user 是用户，self 是你自己，其他成员的意见仅供协作。只输出自己的公开发言。', instruction].filter(Boolean).join('\n')
  return { user, images, recent, currentIndex, room, system, sourceId: `group:${group.id}:${user.seq}` }
}
