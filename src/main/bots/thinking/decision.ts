import type { Bot } from '../../../shared/bots'
import type { BotTurn } from '../runtime/turn'
import { activityPrompt } from '../autonomy/decision'
import { audience } from '../feedback/audience'
import { deliberate, perceptionNotes, thinkingNotes } from './deliberation'
import { recallGuide, recallView } from '../perception/recall'
import { habitPrompt } from '../evolution/habits'
import { occasionPrompt } from '../evolution/occasions'
import { feelingPrompt } from '../evolution/feelings'
import { dissonancePrompt } from '../evolution/dissonance'
import { pacePrompt } from './social-drive'
import { voicePrompt } from './voice'
import { mirrorPrompt } from './mirror'
import { fulfillmentPrompt } from '../feedback/fulfillment'
import { pendingPlans, planPrompt } from '../feedback/plans'
import { aliasPrompt, contactPrompt, psychePrompt } from './psyche'
import { perceptionContext, windowDecision, windowPerception, windowPlans, windowWaits,
  type Ticket, type WindowInput, type WindowPlan } from '../perception/windows'
import { PERCEPTION_FORMAT, thinkingFormat } from '../prompts'
import type { botState } from '../evolution/reflection'
import { localTime } from '../perception/time'
import { goalPrompt } from './long-term'
import { scheduledMotive } from './motives'
import { memoryPolicy } from '../feedback/memory-policy'
import { stagePrompts, type RunStage } from '../runtime/stages'

interface ThinkingRound {
  bot: Bot
  state: ReturnType<typeof botState>
  runStage: RunStage
  signal: AbortSignal
  decisionVision: () => boolean
  wakeActive: boolean
  canSchedule?: boolean
  drive?: Awaited<ReturnType<ThinkingRound['state']['status']>>
  currentWake?: string
  turn: BotTurn
}

export async function thinkWindows(input: WindowInput & { user: string; ticket?: Ticket },
  others: { ticket: Ticket; input: WindowInput }[], reusable: Ticket['prepared'], round: ThinkingRound) {
  const { user, recentDialogue, images, room, native, priorDecision, ticket, pictures = images } = input
  const { bot, state, runStage, signal, decisionVision, wakeActive, currentWake, drive, turn } = round
  const { memories } = turn
  const { available, canRequest } = memoryPolicy(bot)
  const { get, mind, prompt } = stagePrompts(bot)
  const reading = room?.reading
  const replaced = new Set(others.flatMap(({ ticket: { turn } }) =>
    !turn.externalChannel || turn.channelRoom ? [turn.group.id] : []))
  const history = replaced.size ? recentDialogue.filter(line =>
    !(line && typeof line === 'object' && 'groupId' in line && typeof line.groupId === 'string' && replaced.has(line.groupId))) : recentDialogue
  const inputs: WindowInput[] = [{ user, recentDialogue: history, images, pictures, room, native, priorDecision },
    ...others.map(row => row.input)]
  const vision = inputs.some(i => (i.pictures ?? i.images)?.length) && decisionVision()
  const combined = others.length > 0
  const material = perceptionContext(inputs, vision, wakeActive)
  // Only the joint stages share search results. Extraction uses each window's own recalls.
  const facts = combined ? [...new Map([...memories, ...others.flatMap(row => row.ticket.memories ?? [])]
    .map(fact => [fact.id, fact])).values()] : memories
  const view = recallView(facts)
  const query = [user, room?.speaker?.id, room?.speaker?.name, ...(room?.roster.map(m => m.name) ?? []),
    ...others.map(row => JSON.stringify(row.input.recentDialogue))].filter(Boolean).join('\n')
  const context = await state.context(query, facts)
  const { social, character, strategy } = context
  const searches = [query]
  let directory = context.contacts
  const observed = {
    currentTime: '',
    ...(social.length && { social })
  }
  const format = get('understanding')?.outputSchema?.trim()
  const personal = !ticket && !wakeActive && !combined && !room
  const outputFormat = [combined && windowPerception, format || PERCEPTION_FORMAT, !format && available && recallGuide,
    priorDecision !== undefined && '本轮收到追加消息。对照 priorDecision，明确最新要求、纠正或撤销。旧方案只代表计划。',
    !format && mind.memory && mind.growth && '遇到有辨识度的说法、对上次措辞的评价或纠正，在 dialogue 中保留发言序号和相关短句原文，注明实际回应对象。',
    !format && personal && mind.memory && '若用户明确说出约定、日期或周期，在 dialogue 中逐字保留相关原话，供思考核对。',
    wakeActive && 'wakeIntent 是自主计划，区分自身目标和用户要求。',
    room && '保留发言人姓名、完整身份编号、诉求和引用归属。source 标明其他会话，user 是本机用户，self 是自己。',
    format && available && '选中记忆的编号列入 memoryIds。',
    reading && !combined && '按 id 区分同名者。保留 inBatch 的消息序号 seq、点名和附件归属。replyTarget 仅标明投递触发消息。media 为原附件编号，imageSources 和 nativeSources 分别按画面与原生附件顺序列出原附件、发言序号与身份。转换内容见 mediaNotes。还需等补充时仅返回 {"waitSeconds":正整数秒数}。'
  ].filter(Boolean).join(' ')
  const identity = {
    name: bot.name, codingProjects: bot.projects, persona: mind.personality ? bot.settings.persona : undefined,
    ...(character.length && { character })
  }
  const schema = get('decision')?.outputSchema?.trim()
  const channelRequest = (room?.speaker || reading) && canRequest
  const track = mind.memory && !reusable
  const psyche = track && !wakeActive ? await state.outlook([ticket, ...others.map(row => row.ticket)]
    .map(t => audience(t?.turn))).catch(error => {
      console.warn('读取心理状态失败', error)
      return undefined
    }) : undefined
  const pending = track && round.canSchedule && (personal || wakeActive) ? pendingPlans(bot.wakeup?.plans?.filter(p => p.id !== currentWake)) : undefined
  const decisionFormat = [psyche && !schema && '参考 psyche.windows 中的对应窗口。' + pacePrompt, !schema && pending?.length && planPrompt, !schema && available && facts.length && recallGuide, track && !schema && psychePrompt,
    psyche && !schema && mind.growth && voicePrompt,
    psyche && !schema && '仅按本次真实交流体验选填 psyche.exchange：共鸣、被理解、化解误会、被敷衍、持续打扰、平淡。区分礼貌应答与真实体验，同一体验只报一次。',
    track && !schema && personal && goalPrompt,
    track && !schema && personal && occasionPrompt,
    track && !schema && (personal || wakeActive) && habitPrompt,
    track && !schema && (personal || wakeActive) && fulfillmentPrompt,
    track && !schema && mind.mood && feelingPrompt,
    track && !schema && mind.people && mirrorPrompt,
    track && !schema && (mind.people ? contactPrompt : '主动联系时用 psyche.contact:{topic,behavior} 简述话题和行为。'),
    track && !schema && (mind.awareness || mind.values) && dissonancePrompt,
    track && !schema && mind.mood && facts.length && '若某条选中记忆与此刻的情绪体验契合，在 psyche.moodId 填对应记忆编号。依据情境和感受，避免仅凭相同字眼选择。',
    track && !schema && !ticket && !wakeActive && aliasPrompt, combined && windowDecision, schema || thinkingFormat(mind, combined),
    material.images?.length && '普通回查省去图片。需要感知复核画面时，在 perceptionRequest 同级加 "reviewImages":true。',
    priorDecision !== undefined && '根据追加消息修订方案，以最新要求为准，已执行事项由行动核对工具回执，避免重复执行。',
    wakeActive && activityPrompt(true, !!round.canSchedule, true),
    wakeActive && '优先履行已安排的事项。若更新 activeThought，在 psyche.motive 中标明 continueCurrent:true；计划和尝试不算完成。结合兴趣、共同经历和近况，判断是否探索新问题、阅读获准群聊或维护联系。兴趣是倾向，疲劳高时减少额外活动与后续排期。',
    wakeActive && mind.people && '结合已有约定、对方近况和交流边界，判断是否适合跟进、关心或修复误会。计划联系与实际互动分开记录。',
    (combined || room) && mind.people && '沿用发言人的完整身份编号，区分本人和转述。',
    (channelRequest || (combined && canRequest)) && '外部渠道可用 memoryRequest 申请本轮记忆提炼。',
    material.hasTargets && '回复时给 replySeq（首条引用序号，全群填 null），多人分别在步骤中注明序号。'
  ].filter(Boolean).join(' ')
  const botState = mind.mood ? await state.emotion() : undefined
  const waits = new Map<number, number>()
  let plans: WindowPlan[] = []
  let seconds = reusable?.seconds ?? false
  const runDecision = () => deliberate(signal, async (question, prior, selectedIds, includeImages) => {
    if (question === 'localTimeSeconds') {
      seconds = true
      observed.currentTime = localTime(new Date(), true)
      const output = '本机时间：' + observed.currentTime
      return { output, notes: output, selected: [], discard: [], waitSeconds: undefined }
    }
    if (question && mind.people) {
      searches.push(question)
      directory = (await state.context(searches.join('\n'))).contacts
    }
    signal.throwIfAborted()
    observed.currentTime = localTime(new Date(), seconds)
    const showImages = includeImages && !!material.images?.length
    return runStage('understanding', prompt('understanding'), {
      ...observed, ...material.observe(showImages),
      ...(available && { memorySearchResults: view(facts, selectedIds) }),
      outputFormat, ...(mind.people && directory && { contacts: directory }),
      ...(question && { perceptionRequest: question, prior, selectedIds }),
      ...(question && combined && { priorWaits: Array.from(waits, ([window, waitSeconds]) => ({ window, waitSeconds })) })
    }, text => {
      if (combined) windowWaits(text, inputs, waits)
      return perceptionNotes(text, observed.currentTime, facts, !!format, !!reading && !combined)
    }, showImages ? material.images : undefined, undefined, material.native)
  }, (understanding, selected) => runStage('decision', prompt('decision', combined), {
    ...identity, instructions: bot.instructions, rules: bot.rule, botState,
    psyche, ...(pending?.length && { pendingPlans: pending }), ...(drive && { activeGoal: drive.activeGoal, inner: drive.inner, affect: drive.affect, interests: drive.interests, fatigue: drive.fatigue,
      options: drive.options, activeThought: scheduledMotive(drive.urges, currentWake), responses: drive.responses }), currentTime: observed.currentTime,
    understanding, ...(selected.length && { memorySearchResults: view(selected) }),
    ...(mind.people && directory && { contacts: directory }),
    ...(strategy.length && { strategy }), outputFormat: decisionFormat,
    ...material.decide(waits)
  }, text => {
    const single = thinkingNotes(text, !!schema, wakeActive)
    if (!combined || single.question) return single
    plans = windowPlans(text, inputs.length, !!schema, waits)
    return { output: plans.map((p, i) => '窗口 ' + (i + 1) + '：' + (p.formatError || p.output)).join('\n'),
      formatError: plans.find(p => p.formatError)?.formatError }
  }, material.pictures))
  if (combined) turn.sharedRecall = facts
  const result = reusable ? { plan: reusable, understanding: '', output: '' }
    : await runDecision().finally(() => { turn.sharedRecall = undefined })
  if (!result.plan) return { waitSeconds: result.waitSeconds } as const
  const plan: WindowPlan = plans[0] ?? result.plan
  if (!pending?.length && plan.psyche && typeof plan.psyche === 'object' && 'planReviews' in plan.psyche)
    delete plan.psyche.planReviews
  if (combined) {
    for (const [i, row] of others.entries()) {
      const part = plans[i + 1]!
      if (part.formatError) row.ticket.error = part.formatError
      else row.ticket.prepared = { ...part, seconds }
    }
  }
  if (combined && plan.formatError) throw new Error(plan.formatError)
  if (plan.waitSeconds) return { waitSeconds: plan.waitSeconds } as const
  const source = { decision: plan.output, ...(!combined && !reusable && { understanding: result.understanding }) }
  const snapshot = reusable ? undefined : { understanding: result.output, decision: result.plan.output, facts }
  return { plan, seconds, identity, botState, source, snapshot, mind, channelRequest, actionFormat: get('action')?.outputSchema }
}
