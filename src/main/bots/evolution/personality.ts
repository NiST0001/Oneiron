import { randomUUID } from 'node:crypto'
import { retention } from './decay'
import type { BotOperation, Dimension, Fact, Insight, Mind } from '../../../shared/bots'

const purposes = {
  strategy: '工作经验与策略', preference: '对话者的稳定偏好，区分一次性指令',
  growth: '自身性格与情境差异', values: '从反复取舍归纳价值观，区分临时情绪和指令',
  relationship: '与当前对话者的熟悉程度、共同经历与交流边界',
  awareness: '综合性格、价值观、关系和经历，以第一人称概括自我变化、矛盾和期望'
} satisfies Record<Dimension, string>

export const dimensions = Object.keys(purposes) as Dimension[]
export function learning(mind: Mind) {
  return dimensions.filter(kind => mind[kind]).map(kind => [kind, purposes[kind]] as const)
}

export type Learn = Extract<BotOperation, { action: 'learn' }>
type Source = Pick<Fact, 'id' | 'revision' | 'content'>
export interface Feature {
  id: string; kind: Dimension; name: string; context: string; summary: string
  left: string; right: string; value: number; confidence: number; stability: number
  locked: boolean; updated: number
  evidenceAt?: number; repetition?: number
}
export interface Change { at: number; reason: string; before?: Feature; after?: Feature; sources: Source[] }
export interface MindEdit { revision: number; id: string; edit: 'lock' | 'reset' | 'clear' | 'update'; summary: string; value: number }

export const halfLife = 180 * 86400000
export const visible = (item: Feature, now: number) => ({ ...item, confidence: item.locked ? item.confidence :
  item.confidence * retention(Math.max(0, now - item.updated), halfLife) })
const clamp = (x: number, min = 0) => Math.max(min, Math.min(1, x))

const day = 86_400_000
type Evidence = Pick<Fact, 'confidence' | 'evidenceAt'>

// Closely spaced observations share influence, including across reviews.
// Use the conversation clock, not the time the reflection happened to run.
function influence(prior: Feature | undefined, sources: Evidence[], now: number) {
  let last = prior?.evidenceAt, repetition = prior?.repetition ?? 0, mass = 0
  const dated = sources.map(s => ({ at: Math.min(now, s.evidenceAt ?? now), trust: clamp(s.confidence / 90) }))
  for (const { at, trust } of dated.sort((a, b) => a.at - b.at || b.trust - a.trust)) {
    if (!trust) continue
    const gap = last == null ? Infinity : Math.max(0, at - last)
    repetition *= Math.exp(-3 * gap / day)
    mass += trust * retention(now - at, halfLife) / (1 + repetition) ** 2
    repetition += trust
    last = Math.max(last ?? at, at)
  }
  return { mass, repetition, evidenceAt: last }
}

export function evolve(prior: Feature | undefined, p: Insight, sources: Evidence[], now: number): Feature | undefined {
  if (prior?.locked || sources.length < (prior ? 1 : 2)) return
  const name = p.name.trim(), context = p.context?.trim() ?? ''
  const target = clamp(Number.isFinite(p.target) ? p.target! : 0, -1)
  const impact = clamp(Number.isFinite(p.impact) ? p.impact! : 1)
  const { mass, ...clock } = influence(prior, sources, now)
  const strength = mass * impact
  if (!strength) return
  const value = prior?.value ?? 0, stability = prior?.stability ?? 0
  const confidence = prior ? visible(prior, now).confidence : 0.3
  const conflict = value * target < 0
  // Counterexamples first weaken conviction; later observations move the trait
  // more freely. Even a long-established preference can change direction.
  const adjust = (current: number, limit: number, rate: number, loss: number) => conflict
    ? current * Math.exp(-loss * strength)
    : limit + (current - limit) * Math.exp(-rate * strength)
  const step = (1 - 0.9 ** (strength / 1.25)) * (1 - 0.8 * stability) * (conflict ? 0.55 : 1)
  return { id: prior?.id ?? randomUUID(), kind: p.kind, name, context, summary: p.summary.trim(),
    left: prior?.left ?? p.left ?? '', right: prior?.right ?? p.right ?? '', locked: false, updated: now,
    ...clock, value: value + step * (0.96 * target - value),
    stability: adjust(stability, 0.9, 0.026, 0.22),
    confidence: Math.min(0.99, adjust(confidence, 0.97, 0.066, 0.16)) }
}

export function manual(item: Feature, op: MindEdit, at: number): Change {
  const before = visible(item, at)
  if (op.edit === 'reset' || op.edit === 'clear') return { at, before, reason: '手动重置', sources: [] }
  const lock = op.edit === 'lock'
  const after = lock ? { ...before, locked: !item.locked, updated: at } :
    { ...before, summary: op.summary.trim() || before.summary, value: clamp(op.value, -1), updated: at }
  return { at, before, after, reason: lock ? (after.locked ? '手动锁定' : '手动解锁') : '手动修改', sources: [] }
}
