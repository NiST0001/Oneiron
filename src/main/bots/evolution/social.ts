import type { Speaker } from '../feedback/audience'
import type { Psyche } from '../thinking/psyche'
import type { Affect, Resting } from './affect'
import type { Rhythm } from './rhythm'
import type { Link } from '../thinking/people'
import { retention } from './decay'
import { noteConversation } from './tempo'

export type ChatExperience = Pick<Psyche, 'listening' | 'load'> & { pressure?: number }
export interface Participation { voice?: import('./voice').Trial; load?: Psyche['load']; experience?: number; cost: number }
type Rapport = Rhythm['rapport']
type Current = Rhythm & { affect: Affect }

export const socialBaseline = { social: 50, tolerance: 75 }
export function socialBias(traits = socialBaseline) {
  return Math.max(-1, Math.min(1, (traits.social - socialBaseline.social) / 15))
}

function bondWeight(rapport: NonNullable<Rapport>, at: number) {
  return retention(Math.max(0, at - rapport.at), 30 * 86_400_000)
}

export function restingConnection(rapport: Rapport, at: number) {
  return rapport ? rapport.value * bondWeight(rapport, at) : 0
}

// Rebase the whole snapshot only when editing. Unmentioned people keep their original decay.
function reviseBonds(previous: Rapport, at: number, changes: Map<string, number | null>): Rapport {
  if (!changes.size) return previous
  const weight = previous ? bondWeight(previous, at) : 1
  const bonds = new Map<string, number>()
  for (const [id, value] of Object.entries(previous?.bonds ?? {})) bonds.set(id, value * weight)
  for (const [id, value] of changes) {
    if (value === null) bonds.delete(id)
    else bonds.set(id, value)
  }
  if (!bonds.size) return
  const total = [...bonds.values()].reduce((a, b) => a + b, 0)
  return { at, bonds: Object.fromEntries(bonds), value: total / (bonds.size + 1) }
}

export function connection(links: Link[] = [], observations: unknown, previous?: Rapport, at = Date.now()) {
  const changes = new Map<string, number | null>()
  for (const link of links) if (link.from === 'self' && link.status !== 'confirmed') changes.set(link.to, null)
  for (const item of Array.isArray(observations) ? observations : []) {
    const link = links[item?.index - 1]
    if (link?.from === 'self' && link.status === 'confirmed' && changes.get(link.to) == null &&
        [1, 0, -1].includes(item.direction)) changes.set(link.to, item.direction)
  }
  return reviseBonds(previous, at, changes)
}

function relationship(rapport: Rapport, speakers: Speaker[], at: number) {
  if (!rapport?.bonds || !speakers.length) return { warmth: 0 }
  const ids = new Set(speakers.map(s => s.profileId ?? s.person))
  let sum = 0
  for (const id of ids) sum += rapport.bonds[id] ?? 0
  const [id] = ids
  return { warmth: sum / ids.size * bondWeight(rapport, at),
    peer: ids.size === 1 && id && Object.hasOwn(rapport.bonds, id) ? id : undefined }
}

export function relationshipCost(rapport: Rapport, speakers: Speaker[], at: number) {
  return 1 - relationship(rapport, speakers, at).warmth * 0.5
}

export function noteParticipation(rhythm: Rhythm, speakers: Speaker[], chat?: ChatExperience) {
  const { lastContact, at, conversationDensity = 1 } = rhythm
  const density = lastContact == null ? 0 : conversationDensity * retention(Math.max(0, at - lastContact), 5 * 60_000)
  rhythm.conversationDensity = density + 1
  rhythm.lastContact = at
  rhythm.activity = noteConversation(rhythm)
  return { ...chat, pressure: (1 + 2 * density / (density + 6)) * relationshipCost(rhythm.rapport, speakers, at) }
}

export function participationImpact(chat?: ChatExperience, traits?: Resting) {
  if (chat?.listening) return {}
  const load = chat?.load === '兴趣交流' ? 0.5 : chat?.load === '情绪冲突' ? 3 : 1
  return { social: -0.5, tolerance: -0.1 * (1 - socialBias(traits) / 3) * (chat?.pressure ?? 1) * load, sharing: -1 }
}

export function hourlyCost(traits: Resting | undefined, fatigue: number, stress: number, engaged: number, pleasure: number, factor: number) {
  return (4 + fatigue * 0.6 + stress * 4) * (1 - engaged * 0.5) * (1 - pleasure * 0.4) * factor * (1 - socialBias(traits) / 3)
}

export function chargeTime(mind: Affect, cost: number, pending?: Participation) {
  if (pending) pending.cost += cost
  else mind.tolerance = Math.max(0, mind.tolerance - cost)
}

// One exchange has one outcome. A verified reaction takes precedence over inferred tone.
export function exchangeTone(input?: Psyche, mood = true) {
  const tone = input?.exchange
  if (tone === '共鸣' || tone === '被理解' || tone === '化解误会') return 0.85
  if (tone === '被敷衍' || tone === '持续打扰') return -0.8
  if (tone === '平淡') return 0
  if (input?.load === '情绪冲突') return -0.7
  let signal = 0
  if (mood && Array.isArray(input?.feelings)) for (const row of input.feelings) {
    if (row?.cause !== '交流' || !(row.intensity > 0)) continue
    const sign = ['开心','安心','惊喜'].includes(row.emotion) ? 1
      : ['紧张','生气','难过','失落'].includes(row.emotion) ? -1 : 0
    const value = sign * Math.min(row.intensity / 100, 1)
    if (Math.abs(value) > Math.abs(signal)) signal = value
  }
  if (signal) return signal
  const hint = (input?.affect as { satisfaction?: number })?.satisfaction
  return (input?.load === '闲聊' || input?.load === '兴趣交流') && typeof hint === 'number'
    ? Math.tanh(hint / 6) * 0.6 : 0
}

export function settleExchange(rhythm: Current, peers: Speaker[], tone = 0, cost = 0) {
  const { affect, rapport, at } = rhythm
  const { warmth: closeness, peer } = relationship(rapport, peers, at)
  if (cost) chargeTime(affect, cost * (1 - closeness * 0.5))
  if (!tone) return
  const sensitivity = 1 + Math.sign(tone) * socialBias(rhythm.resting) * 0.2
  const room = tone > 0 ? 100 - affect.tolerance : affect.tolerance
  affect.tolerance += tone * sensitivity * (1 + Math.sign(tone) * closeness * 0.6) * Math.min(1, room / 25)
  if (tone > 0 && closeness > 0) affect.fatigue -= tone * closeness * Math.min(0.8, affect.fatigue * 0.08)

  if (peer) {
    const value = closeness + (Math.sign(tone) - closeness) * 0.04 * Math.abs(tone)
    rhythm.rapport = reviseBonds(rapport, at, new Map([[peer, value]]))
  }
}
