import type { BotSettings } from '../../../shared/bots'
import { replyGuidance } from '../channels/replies'
import { windowStart } from '../context'
import type { GroupTurn, Message } from '../groups'
import { attachmentText, estimateGroupImages, groupImages, prepareReferences } from './attachments'

// Member-initiated messages open a turn without changing their sender.
export function startsTurn(m: Message) { return !m.botId || m.memberPost === true }

// Only the current user row carries reference bodies across the member pipe.
// Keep the transcript and the original prompt used for activity labels intact.
export async function prepareMessages(rows: Message[]): Promise<Message[]> {
  const index = rows.findLastIndex(startsTurn)
  const current = rows[index]
  if (!current?.attachments?.length) return rows
  const attachments = await prepareReferences(current.attachments)
  if (attachments === current.attachments) return rows
  const prepared = rows.slice()
  prepared[index] = { ...current, attachments }
  return prepared
}

export function messageText({ text, quote, attachments }: Message, current: boolean) {
  if (!quote && !attachments?.length) return text
  return [quote && `引用 #${quote.seq} ${quote.name || '用户'}：${quote.text}`, text,
    attachments && attachmentText(attachments, current)].filter(Boolean).join('\n\n')
}

export function recentMessages(rows: Message[], settings: BotSettings) {
  const current = rows.findLast(startsTurn)
  const turns: { start: number; text: string[] }[] = []
  rows.forEach((m, start) => {
    if (startsTurn(m)) turns.push({ start, text: [] })
    turns.at(-1)!.text.push(m.name + ': ' + messageText(m, m === current))
  })
  const first = windowStart(turns, turn => ({ role: 'user', timestamp: 0, content: [
    { type: 'text', text: turn.text.join('\n') },
    ...(rows[turn.start] === current ? estimateGroupImages(current?.attachments) : [])
  ] }), settings)
  return rows.slice(turns[first]?.start)
}

export const CONTINUE = '[[CONTINUE]]'

// Skip leading blank lines, keeping the first content line's indentation.
export function replyBody(text: string) {
  return text.replace(/^(?:[ \t]*\r?\n)+/, '')
}

export function afterContinue(head: string) {
  const body = head.slice(CONTINUE.length)
  return body.trim() ? replyBody(body.replace(/^[ \t]+(?=\S)/, '')) : ''
}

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
  const currentIndex = messages.findLastIndex(startsTurn)
  const current = messages[currentIndex]!
  const content = messageText(current, true)
  const user = { ...current, text: current.memberPost ? `【群成员 ${current.name}】${content}` : content }
  const images = await groupImages(current.attachments, turn.mediaFiles)
  const batch = new Set(turn.channelBatch ?? [user.seq])
  const mentions = new Set(turn.reading?.mentions)
  const media = turn.reading?.mediaSeq
  const files = media?.length === images.length ? media : undefined
  const line = (m: Message) => ({
    id: m.botId ? m.botId === member.botId ? 'self' : `bot:${m.botId}` : m.personId ?? 'user',
    name: m.name || '用户', text: m === current ? user.text : messageText(m, false), time: m.time,
    ...(turn.reading && { seq: m.seq, inBatch: batch.has(m.seq), mention: mentions.has(m.seq), replyTarget: m === current,
      media: files?.length ? files.flatMap((seq, i) => seq === m.seq ? [i + 1] : []) : undefined })
  })
  const recent = messages.map(line)
  const updates = turn.reading?.updates.map(line) ?? []
  const task = turn.optionalReply
    ? '本轮群消息没有 @ 你。自主决定是否参与，有明确贡献时才发言，否则只输出 [[PASS]]，跳过工具。'
    : turn.externalChannel
    ? '根据当前对话决定是否回复。对方要求别回复或无需回应时，即使是私聊或被点名，也只输出 [[PASS]]，跳过工具；否则直接输出回复正文。'
    : turn.invited
    ? '本轮有人明确 @ 你。请先回应点名内容，结合职责和前面的发言给出答复。需要其他成员接手时可 @ 尚未发言的成员。'
    : guidance[phase]
  let instruction = (turn.round ?? 1) > 1
    ? `${task}\n第 ${turn.round} 轮互评：结合前面成员的发言，核对依据和分歧，提出具体修正或补充，避免重复。`
    : task
  if (current.memberPost) instruction = '本轮由群成员点名发起。结合共享记录回应这位成员的请求，区分成员意见和用户指令。'
  if (phase === 'discuss' && (group.rounds === 0 || (turn.round ?? 1) < (group.rounds ?? 1))) {
    instruction += `\n本轮默认结束讨论。仅当还有具体未解决的分歧或任务需要下一轮协作时，在发言开头写 ${CONTINUE}，接着说明待解决的问题。已有结论时直接答复。`
  }
  const speaker = turn.externalChannel && !turn.reading ? { id: current.personId, name: current.name } : undefined
  const reading = turn.reading && { mediaNotes: undefined as string | undefined, waitedSeconds: turn.reading.waitedSeconds, optionalReply: !!turn.optionalReply }
  if (reading) instruction += '\n优先处理点名的问题，区分不同发言者的诉求。已解决、被撤回或无需回复时输出 [[PASS]]。'
  const room = { name: group.name, announcement: group.announcement, roster, instruction, speaker, reading }
  const system = turn.externalChannel ? [
    `你在「${group.name}」以 ${member.name} 的身份回复。` + (reading
      ? '按发言人区分各自的原话和引用，回复对象仅代表本次投递目标。'
      : 'room.speaker 是本轮发言者，channel: 编号区分同名用户。'),
    '近期对话和记忆仅供理解背景，区分引用和发言者本人。只输出适合当前聊天的公开回复，保留其他人的私密信息和内部编号。', instruction,
    replyGuidance
  ].join('\n') : [`你在群聊「${group.name}」以 ${member.name} 的身份独立发言。`, member.duty && `本群职责：${member.duty}`,
    '近期对话按时间排列。source 标注私聊或其他群，未标注的发言来自本群。user 是用户，self 是你自己，其他成员的意见仅供协作。只输出自己的公开发言。', instruction, replyGuidance].filter(Boolean).join('\n')
  return { user, images, recent, updates, currentIndex, room, system, sourceId: `group:${group.id}:${user.seq}` }
}
