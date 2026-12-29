import { affectPrompt } from './affect'
import { audience, type Receipt } from './audience'
import { feedbackFor, feedbackPrompt, learnFeedback, recordAction } from './feedback'
import { motives, updateMotives, type Proposal } from '../motives'
import { experience, motivation, type Rhythm } from '../thoughts'

export type Speakers = ReturnType<typeof audience>
export interface Psyche {
  affect?: unknown; feedback?: { id?: string; signal?: string }; seq?: number
  interest?: string; motive?: Proposal; contact?: { topic?: string; behavior?: string }
}
export const psychePrompt = [affectPrompt, feedbackPrompt,
  'psyche 属于当前窗口。多人时用 psyche.seq 指明真实回应者的本轮消息序号。可在 psyche.interest 提取自己产生兴趣的具体主题。',
  `根据语义、人格两极、关系与当时情境，只有仍在意或已经释怀时才填 psyche.motive:{kind:${motives.join('/')},topic:简短主题,note:一句自然挂念,resolved:是否已释怀}。沿用同义主题名。疑问、未完事项、新发现、约定均按语境判断，无需凑齐字段。`,
  '主动联系时用 psyche.contact:{topic,behavior} 说明话题与行为，例如吉他、分享。所有历史材料只作背景。'
].join(' ')

export function responses(rhythm: Rhythm) {
  return [...new Set(rhythm.responses?.map(r => r.person))].flatMap(person => feedbackFor(rhythm.responses, person))
}

export function perspective(rhythm: Rhythm, speakers: Speakers) {
  return speakers.map(({ person, room, seq, at }) => {
    const history = feedbackFor(rhythm.responses, person)
    const pending = rhythm.receipts?.filter(r => (r.person === person || (room && r.room === room)) && (!at || r.at <= at) &&
      !history.some(item => item.id === r.id && item.signal !== '待回应' && item.signal !== '沉默'))
    return { seq, person, history, pending: pending?.map(({ id, text, at }) => ({ id, text, at })),
      thoughts: rhythm.urges?.filter(item => item.person === person) }
  })
}

export function contact(rhythm: Rhythm, receipt: Receipt, action?: Psyche['contact']) {
  const topic = typeof action?.topic === 'string' && action.topic.trim() || receipt.text
  const behavior = typeof action?.behavior === 'string' && action.behavior.trim() || '交流'
  const row = { ...receipt, topic, behavior }
  rhythm.receipts = [row, ...(rhythm.receipts ?? []).filter(r => r.id !== receipt.id &&
    !(r.person === row.person && r.room === row.room && r.topic === topic && r.behavior === behavior))]
  if (row.person) rhythm.responses = recordAction(rhythm.responses, row.person, topic, behavior, row.id, row.at)
}

export function absorb(previous: Rhythm | undefined, event: 'chat' | 'wake' | 'rest' | 'tool', input?: Psyche, speakers: Speakers = []) {
  const speaker = speakers.length === 1 ? speakers[0] : speakers.find(s => s.seq === input?.seq)
  const topic = typeof input?.interest === 'string' && input.interest.trim()
  const rhythm = experience(previous, event, topic && speaker?.replyId ? { topic, id: speaker.replyId } : undefined, input?.affect)
  if (input?.motive && (speaker || event !== 'chat')) {
    rhythm.urges = updateMotives(rhythm.urges ?? [], { ...input.motive, person: speaker?.person }, undefined)
  }
  if (!speaker?.replyId || !input?.feedback?.id) return rhythm
  const { person, replyId, room, at } = speaker
  const sent = rhythm.receipts?.find(r => r.id === input.feedback?.id && (r.person === person || (room && r.room === room)))
  if (!sent || (at && at < sent.at)) return rhythm
  const before = rhythm.responses
  const linked = recordAction(before, person, sent.topic, sent.behavior, sent.id, sent.at)
  const next = learnFeedback(linked, person, replyId, input.feedback, Math.max(sent.at + 1, at ?? Date.now()))
  if (next !== linked) rhythm.responses = next
  return rhythm
}

export function choices(rhythm: Rhythm) {
  const drive = motivation(rhythm)
  return { ...drive, responses: responses(rhythm), options: [...drive.urges.filter(item => !item.scheduled),
    { kind: '休息', strength: Math.max(drive.fatigue, 100 - (drive.affect?.energy ?? 85)) }] }
}
