import { exchangeTone, settleExchange, type Participation } from '../evolution/social'
import { affectPrompt, expressionPrompt } from '../evolution/affect'
import { matchesReceipt, type Receipt, type Speaker } from '../feedback/audience'
import { feedbackFor, feedbackPrompt, forecast, learnFeedback, registerDelivery, sameContact, type Forecast } from '../feedback/responses'
import { addFeeling, welcomed, type Expression } from '../evolution/feelings'
import { recordDissonance } from '../evolution/dissonance'
import { mirrorView, reflectImage, type Mirror } from './mirror'
import { finishWake, motives, recordMotive, type Proposal, type WakeResult } from './motives'
import { identity } from './identity'
import { messageSource, type TopicEvidence } from './topic'
import { urgesOf } from './topic-state'
import { experience, motivation, type Rhythm } from '../evolution/rhythm'

export type Speakers = Speaker[]
type Mind = { pending?: Participation; mood?: boolean; social?: boolean; network?: boolean; awareness?: boolean; values?: boolean }
export interface Psyche {
  voice?: import('../evolution/voice').VoiceChoice
  planReviews?: import('../../../shared/bots').PlanReview[]
  listening?: boolean
  exchange?: '共鸣' | '被理解' | '化解误会' | '被敷衍' | '持续打扰' | '平淡'
  load?: import('../evolution/workload').Load
  fulfill?: import('../feedback/fulfillment').Fulfillment
  feelings?: Parameters<typeof addFeeling>[1][]
  disclosure?: string
  release?: Expression
  dissonance?: unknown
  goal?: unknown
  habit?: string
  occasion?: unknown
  mirror?: Mirror
  myQQ?: { add?: string[]; remove?: string[] }
  reactions?: { seq: number; id: string; signal: string }[]
  affect?: unknown; feedback?: { id?: string; signal?: string }; seq?: number
  moodId?: string; moodAnchor?: Rhythm['moodAnchor']
  interest?: string; sameInterest?: string; motive?: Proposal; contact?: { topic?: string; behavior?: string } & Forecast
}
export const contactPrompt = '主动联系前用 psyche.contact:{topic,behavior,expected} 说明话题、行为和对方可能的回应（拒绝、暂缓、欢迎或主动延续）。结合过往反馈和当下情境估计，缺乏依据时省略 expected。预期仅用于事后比较，尊重实际意愿。'
export const psychePrompt = [affectPrompt, expressionPrompt, feedbackPrompt,
  'psyche 属于当前窗口。person 是联系人档案的原始编号，knownAs 仅关联交流经验和偏好。人物与关系沿用 person，权限仍取实际账号。多人时用 psyche.seq 指明真实回应者的本轮消息序号。多条回应分别填 psyche.reactions:[{seq,id,signal}]，每条来信只判一次。可在 psyche.interest 提取自己产生兴趣的具体主题。兴趣和挂念共用主题。按含义关联已有主题，兴趣用 psyche.sameInterest，挂念用 psyche.motive.sameAs，填已有主题名称，区分相似但独立的事情。',
  `根据语义、人格两极、关系与当时情境，只有仍在意或已经释怀时才填 psyche.motive:{kind:${motives.join('/')},topic:简短主题,note:一句自然挂念,resolved:是否已释怀}。沿用同义主题名。疑问、未完事项、新发现、约定均按语境判断，无需凑齐字段。`,
  'tempo 中 freshness 越低越适合换个角度，feltMinutes 是体感分钟，日期与等待期限以实际时钟为准。所有历史材料只作背景。'
].join(' ')

export const aliasPrompt = '仅当本机用户在本轮私聊明确声明或纠正自己的 QQ 账号时，照录账号填入 psyche.myQQ:{add:["号码"],remove:["号码"]}。仅限本人声明，示例、转述、引用、群号和权限设置均跳过。'

export { identity, rememberAccounts } from './identity'

// Keep the matching key out of JSON when the display topic would reveal the original message.
const actionTopic = Symbol('actionTopic')

export type ResponseView = Omit<ReturnType<typeof feedbackFor>[number], 'id'> & { [actionTopic]: string }

export function responses(rhythm: Rhythm, now = Date.now()): ResponseView[] {
  const sent = new Map(rhythm.receipts?.map(r => [r.id, r]))
  return feedbackFor(rhythm.responses, undefined, now).map(({ id, ...row }) => {
    const receipt = sent.get(id)
    const topic = receipt && receipt.topic !== receipt.text ? row.topic : '交流'
    return { ...row, topic, [actionTopic]: row.topic, person: identity(rhythm, row.person) }
  })
}

export function withheld(history: ReturnType<typeof responses>, person: string, action?: Psyche['contact']) {
  const topic = typeof action?.topic === 'string' && action.topic.trim()
  const behavior = typeof action?.behavior === 'string' && action.behavior.trim()
  return history.some(item => item.person === person && item.blocked &&
    (item.signal !== '拒绝' || !topic || !behavior || (item[actionTopic] === topic && item.behavior === behavior)))
}

export function perspective(rhythm: Rhythm, speakers: Speakers, mind?: Mind) {
  const learned = responses(rhythm), urges = urgesOf(rhythm.topics, true)
  return speakers.map(speaker => {
    const { profileId: person = speaker.person, seq } = speaker
    const knownAs = identity(rhythm, person)
    const history = learned.filter(row => row.person === knownAs)
    const pending = rhythm.receipts?.filter(r => matchesReceipt(r, speaker))
    return { seq, person, knownAs, history, ...(mind?.social !== false && mirrorView(rhythm, speaker)),
      pending: pending?.map(({ id, text, at }) => ({ id, text, at })),
      thoughts: urges.filter(item => item.person && identity(rhythm, item.person) === knownAs && item.room === speaker.room) }
  })
}

export function contact(rhythm: Rhythm, receipt: Receipt, action?: Psyche['contact'], predict = true) {
  if (rhythm.receipts?.some(r => r.id === receipt.id)) return
  const topic = typeof action?.topic === 'string' && action.topic.trim() || '交流'
  const behavior = typeof action?.behavior === 'string' && action.behavior.trim() || '交流'
  const row = { ...receipt, topic, behavior, ...(predict && forecast(action?.expected)) }
  rhythm.receipts = [row, ...(rhythm.receipts ?? []).filter(r => !sameContact(r, row))]
  if (row.person) rhythm.responses = registerDelivery(rhythm.responses, row, row.person)
  return rhythm.receipts[0]
}

export function absorb(previous: Rhythm | undefined, event: 'chat' | 'wake' | 'rest' | 'tool' | 'thought' | 'read', input?: Psyche,
  speakers: Speakers = [], wake?: WakeResult, interest?: TopicEvidence, mind?: Mind) {
  const speakerFor = (seq?: number) => speakers.find(s => s.seq === seq)
  const speaker = input?.seq === undefined && speakers.length === 1 ? speakers[0] : speakerFor(input?.seq)
  const evidence = speaker?.replyId && (input?.interest || input?.sameInterest)
    ? { id: messageSource(speaker.replyId), topic: input.interest, sameAs: input.sameInterest } : undefined
  const peers = mind?.network && mind.social !== false ? speakers : []
  const rhythm = experience(previous, event, interest ?? evidence, input?.affect, Date.now(), input, peers)
  const responses: { author: Speaker; tone: number }[] = []
  if (mind?.mood !== false && Array.isArray(input?.feelings)) {
    for (const feeling of input.feelings) addFeeling(rhythm, feeling, rhythm.at, event !== 'thought')
  }
  if (mind?.awareness || mind?.values) recordDissonance(rhythm, input?.dissonance, rhythm.at)
  if (input?.moodAnchor) rhythm.moodAnchor = input.moodAnchor
  const active = wake && finishWake(rhythm.topics, wake)
  if (input?.motive && (speaker || event !== 'chat')) {
    const proposal = { ...input.motive, person: speaker?.person, room: speaker?.room }
    recordMotive(rhythm.topics, proposal, { active, messageId: speaker?.replyId })
  }
  if (event === 'chat' && mind?.social !== false && speaker && input?.mirror) reflectImage(rhythm, speaker, input.mirror, rhythm.at)
  const reactions = Array.isArray(input?.reactions) ? input.reactions : []
  const single = speaker && input?.feedback && { ...input.feedback, seq: speaker.seq }
  for (const feedback of [single, ...reactions]) {
    if (!feedback?.id) continue
    const author = speakerFor(feedback.seq)
    if (!author?.replyId) continue
    const sent = rhythm.receipts?.find(r => r.id === feedback.id && matchesReceipt(r, author))
    if (!sent) continue
    const { person, replyId, at } = author
    const linked = registerDelivery(rhythm.responses, sent, person)
    const next = learnFeedback(linked, person, replyId, feedback, Math.max(sent.at + 1, at ?? Date.now()), mind?.social)
    if (next === linked) continue
    rhythm.responses = next
    const learned = next?.[0], gap = learned?.comparison?.gap
    if (learned && learned.replies.length === 1) {
      const tone = { 欢迎: 0.6, 主动延续: 0.85, 拒绝: -1, 暂缓: -0.2, 恢复: 0, 待回应: 0 }[learned.signal]
      responses.push({ author, tone })
    }
    if (sent.relief) {
      if (mind?.mood !== false && (learned?.signal === '欢迎' || learned?.signal === '主动延续')) {
        welcomed(rhythm, sent.relief, rhythm.at)
      }
      rhythm.receipts = rhythm.receipts?.map(row => row === sent ? { ...row, relief: undefined } : row)
    }
    if (mind?.mood !== false && gap && learned?.replies.length === 1) {
      addFeeling(rhythm, { emotion: gap > 0 ? '惊喜' : '失落', cause: gap > 0 ? '回应比预想热烈' : '回应比预想冷淡',
        intensity: Math.round(Math.abs(gap) * 100) }, rhythm.at)
    }
  }
  if (event === 'chat') {
    if (responses.length) {
      const tone = responses.reduce((sum, row) => sum + row.tone, 0) / responses.length
      settleExchange(rhythm, peers.length ? responses.map(row => row.author) : [], tone)
    } else {
      const tone = exchangeTone(input, mind?.mood)
      if (mind?.pending) mind.pending.experience = tone
      else if (!input?.listening) settleExchange(rhythm, peers, tone)
    }
  }
  return rhythm
}

export function choices(rhythm: Rhythm, drive = motivation(rhythm)) {
  return { ...drive, responses: responses(rhythm), options: [...drive.urges.filter(item => !item.scheduled),
    { kind: '休息', strength: Math.max(drive.fatigue, 100 - (drive.affect?.energy ?? 85)) }] }
}
