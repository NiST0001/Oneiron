import type { Fact } from '../../shared/bots'

const hour = 3600_000
export const motives = ['交流', '探索', '跟进', '分享', '关系', '时机'] as const
export type Kind = typeof motives[number]
export interface Urge { kind: Kind; topic: string; strength: number; note?: string; person?: string; scheduled?: string; outcome?: string }
export interface Proposal { kind: Kind; topic: string; memoryId?: string; note?: string; resolved?: boolean; person?: string }

export function fadeMotives(items: Urge[], elapsedHours: number) {
  return items.map(item => ({ ...item, strength: item.strength * 0.5 ** (elapsedHours / (item.kind === '跟进' ? 168 : 48)) }))
    .filter(item => item.strength >= 1).sort((a, b) => b.strength - a.strength)
}

export function updateMotives(items: Urge[], proposal: Proposal | undefined, facts: Fact[] | undefined, scheduled?: string | false) {
  const topic = typeof proposal?.topic === 'string' ? proposal.topic.trim() : ''
  if (!proposal || !motives.includes(proposal.kind) || !topic ||
      (facts && !facts.some(m => m.id === proposal.memoryId && m.content.toLowerCase().includes(topic.toLowerCase())))) return items
  const { kind, person } = proposal
  const prior = items.find(m => m.kind === kind && m.person === person && m.topic.toLowerCase() === topic.toLowerCase())
  const rest = items.filter(m => m !== prior)
  if (proposal.resolved === true) return rest
  const note = typeof proposal.note === 'string' && proposal.note.trim() || prior?.note
  const strength = prior?.strength ?? 0
  return [...rest, { kind, topic, person, note, scheduled: scheduled || prior?.scheduled, outcome: prior?.outcome, strength: strength + (100 - strength) * 0.32 }]
    .sort((a, b) => b.strength - a.strength)
}

export function continuation(items: Urge[], focus: number, draw: number) {
  const candidates = items.filter(item => !item.scheduled && item.note)
  if (!candidates.length) return
  const total = candidates.reduce((sum, item) => sum + item.strength, 0)
  const chance = Math.min(0.8, (focus + candidates[0]!.strength) / 210)
  let ticket = draw * total / chance
  return candidates.find(item => (ticket -= item.strength) < 0)
}

// Language and relationships are interpreted by the decision stage, not string matching.
export function signals(items: Urge[], lastInteraction?: number, now = Date.now()) {
  const date = new Date(now), h = date.getHours()
  const hoursAlone = lastInteraction ? Math.max(0, (now - lastInteraction) / hour) : 0
  const strength = (kind: Kind) => (items.find(m => m.kind === kind && !m.scheduled)?.strength ?? 0) / 100
  const contact = Math.max(1 - Math.exp(-hoursAlone / 48), strength('交流'))
  const curiosity = strength('探索'), follow = strength('跟进'), share = strength('分享')
  const timing = strength('时机'), relationship = strength('关系')
  const night = h < 8 || h >= 22
  return { contact, curiosity, follow, share, timing, relationship,
    boost: Math.max(contact, curiosity, follow, share, relationship, timing) * 0.75 - (night ? 0.25 : 0),
    period: night ? '夜间' : h < 12 ? '上午' : h < 18 ? '下午' : '晚间', weekend: [0, 6].includes(date.getDay()),
    hoursAlone: Math.floor(hoursAlone) }
}
