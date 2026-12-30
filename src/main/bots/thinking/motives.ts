import type { Fact, WakePlan } from '../../../shared/bots'
import { retention } from '../evolution/decay'
import { advanceGoal, nextStep, type GoalState, type WakeResult } from './goal'
import { socialDrive } from './social-drive'
import { addSource, exposeTopic, memoryTopic, messageSource, resolveTopic, strengthen, topicName, type Topic, type TopicHint } from './topic'
export type { WakeResult } from './goal'

export const motives = ['交流', '探索', '跟进', '分享', '关系', '时机'] as const
export type Kind = typeof motives[number]
export interface Urge extends Motive { topic: string }
export interface Motive extends GoalState { localName?: string; kind: Kind; strength: number; note?: string; person?: string; room?: string; sources?: string[] }
export interface Proposal extends TopicHint { kind: Kind; topic: string; memoryId?: string; continueCurrent?: boolean; note?: string; resolved?: boolean; person?: string; room?: string }

export function fadeMotives(items: Motive[], elapsedHours: number) {
  return items.map(item => item.scheduled ? { ...item } : ({ ...item, strength: item.strength * retention(elapsedHours, item.kind === '跟进' ? 168 : 48) }))
    .filter(item => item.scheduled || item.strength >= 1)
}

export function reconcile(items: Motive[], plans: Pick<WakePlan, 'id' | 'previousId'>[]) {
  const ids = new Set(plans.map(plan => plan.id))
  for (const item of items) {
    if (!item.scheduled || ids.has(item.scheduled)) continue
    item.scheduled = nextStep(plans, item.scheduled)
  }
}

// Only the topic is shared. Progress belongs to one kind, person and conversation.
export function recordMotive(topics: Topic[], proposal: Proposal, context: {
  facts?: Fact[]; scheduled?: string; active?: Urge; messageId?: string
}) {
  const { facts, scheduled, active, messageId } = context
  const continuing = proposal.continueCurrent === true && active &&
    (!proposal.kind || proposal.kind === active.kind) &&
    (proposal.person === undefined || proposal.person === active.person) &&
    (proposal.room === undefined || proposal.room === active.room) ? active : undefined
  const { kind, person, room } = continuing ?? proposal
  const evidence = facts && memoryTopic(facts, proposal)
  if (!motives.includes(kind) || (!continuing && facts && !evidence)) return
  const topic = resolveTopic(topics, continuing ?? evidence ?? proposal)
  if (!topic) return
  const prior = topic.motives.find(m => m.kind === kind && m.person === person && m.room === room)
  const source = messageId ? messageSource(messageId) : evidence?.id
  if (messageId && source && prior?.sources?.includes(source)) return
  const plan = prior?.scheduled ?? scheduled
  if (proposal.resolved === true && !plan) {
    topic.motives = topic.motives.filter(m => m !== prior)
    if (!topic.interest && !topic.motives.length) topics.splice(topics.indexOf(topic), 1)
    return
  }
  const note = typeof proposal.note === 'string' && proposal.note.trim() || prior?.note
  exposeTopic(topic, source)
  const sources = addSource(prior?.sources ?? [], source)
  const label = topicName(proposal.topic)
  const localName = prior ? prior.localName : person && label !== topic.topic ? label : undefined
  const next = { kind, person, room, note, localName, ...(sources.length && { sources }),
    scheduled: plan, outcome: prior?.outcome, strength: strengthen(prior?.strength ?? 0, 0.32) }
  if (prior) Object.assign(prior, next)
  else topic.motives.push(next)
  return topic
}

export function scheduledMotive<T extends Motive>(items: T[], id?: string) {
  return id ? items.find(item => item.scheduled === id) : undefined
}

export function finishWake(topics: Topic[], wake: WakeResult) {
  for (const topic of topics) {
    const active = scheduledMotive(topic.motives, wake.id)
    if (!active) continue
    advanceGoal(active, wake)
    return { ...active, topic: topic.topic }
  }
}

export function continuation(items: Urge[], focus: number, draw: number) {
  const candidates = items.filter(item => !item.scheduled && item.note)
  if (!candidates.length) return
  const total = candidates.reduce((sum, item) => sum + item.strength, 0)
  const chance = Math.min(0.8, 0.15 + (focus + candidates[0]!.strength) / 210)
  let ticket = draw * total / chance
  return candidates.find(item => (ticket -= item.strength) < 0)
}

// Language and relationships are interpreted by the decision stage, not string matching.
export function signals(items: Urge[], lastInteraction?: number, now = Date.now(), longingStrength = 0) {
  const date = new Date(now), h = date.getHours()
  const social = socialDrive(lastInteraction, now, longingStrength)
  const strength = (kind: Kind) => (items.find(m => m.kind === kind && !m.scheduled)?.strength ?? 0) / 100
  const contact = Math.max(social.contact, strength('交流'))
  const curiosity = strength('探索'), follow = strength('跟进'), share = strength('分享')
  const timing = strength('时机'), relationship = strength('关系')
  const night = h < 8 || h >= 22
  return { contact, curiosity, follow, share, timing, relationship,
    boost: Math.max(contact, curiosity, follow, share, relationship, timing) * 0.75 - (night ? 0.25 : 0),
    period: night ? '夜间' : h < 12 ? '上午' : h < 18 ? '下午' : '晚间', weekend: [0, 6].includes(date.getDay()),
    hoursAlone: social.hoursAlone }
}
