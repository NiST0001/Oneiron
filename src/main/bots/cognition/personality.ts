import { randomUUID } from 'node:crypto'
import type { BotOperation, Dimension, Fact, Insight } from '../../../shared/bots'

export type Learn = Extract<BotOperation, { action: 'learn' }>
type Source = Pick<Fact, 'id' | 'revision' | 'content'>
export interface Feature {
  id: string; kind: Dimension; name: string; context: string; summary: string
  left: string; right: string; value: number; confidence: number; stability: number
  locked: boolean; updated: number
}
export interface Change { at: number; reason: string; before?: Feature; after?: Feature; sources: Source[] }
export interface MindEdit { revision: number; id: string; edit: 'lock' | 'reset' | 'clear' | 'update'; summary: string; value: number }

export const halfLife = 180 * 86400000
export const visible = (item: Feature, now: number) => ({ ...item, confidence: item.locked ? item.confidence :
  item.confidence * 0.5 ** (Math.max(0, now - item.updated) / halfLife) })
const clamp = (x: number, min = 0) => Math.max(min, Math.min(1, x))

export function evolve(prior: Feature | undefined, p: Insight, count: number, now: number): Feature | undefined {
  if (prior?.locked || count < (prior ? 1 : 2)) return
  const name = p.name.trim(), context = p.context?.trim() ?? ''
  const target = clamp(Number.isFinite(p.target) ? p.target! : 0, -1)
  const impact = clamp(Number.isFinite(p.impact) ? p.impact! : 1)
  if (!impact) return
  const value = prior?.value ?? 0, stability = prior?.stability ?? 0
  const conflict = value * target < 0
  return { id: prior?.id ?? randomUUID(), kind: p.kind, name, context, summary: p.summary.trim(),
    left: prior?.left ?? p.left ?? '', right: prior?.right ?? p.right ?? '', locked: false, updated: now,
    value: value + 0.1 * impact * (1 - stability) * (target - value),
    stability: Math.min(0.95, clamp(stability + (conflict ? -0.08 : 0.04) * count)),
    confidence: clamp((prior ? visible(prior, now).confidence : 0.3) + (conflict ? -0.08 : 0.1) * count) }
}

export function manual(item: Feature, op: MindEdit, at: number): Change {
  const before = visible(item, at)
  if (op.edit === 'reset' || op.edit === 'clear') return { at, before, reason: '手动重置', sources: [] }
  const lock = op.edit === 'lock'
  const after = lock ? { ...before, locked: !item.locked, updated: at } :
    { ...before, summary: op.summary.trim() || before.summary, value: clamp(op.value, -1), updated: at }
  return { at, before, after, reason: lock ? (after.locked ? '手动锁定' : '手动解锁') : '手动修改', sources: [] }
}
