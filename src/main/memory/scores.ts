import type { MemoryChange } from '../../shared/bots'

const day = 86_400_000
export const score = (n: number) => Math.round(Math.max(0, Math.min(100, n)))

type Rated = { weight: number; confidence: number; scoredAt?: number | null }

export function visibleFact<T extends Rated>({ scoredAt, ...fact }: T, now = Date.now()) {
  // Manual and legacy rows have no automatic rating clock.
  if (scoredAt != null) fact.confidence = score(fact.confidence * 0.5 ** (Math.max(0, now - scoredAt) / (365 * day)))
  return fact
}

export function rateFact(change: MemoryChange, prior: Rated | undefined, at: number) {
  const weight = score(change.weight), confidence = score(change.confidence)
  // A single observation can be reliable without being important.
  const initial = (value: number, knee: number, slope: number) =>
    Math.round(value <= knee ? value : knee + (value - knee) * slope)
  if (!prior) return { weight: initial(weight, 60, 0.55), confidence: initial(confidence, 80, 0.6), scoredAt: at }

  const scoredAt = Math.max(prior.scoredAt ?? at, at)
  const elapsed = prior.scoredAt == null ? 0 : (scoredAt - prior.scoredAt) / day
  const gain = 0.32 * -Math.expm1(-elapsed / 2)
  const revise = (current: number, proposal: number) => {
    if (proposal === 0) return 0
    // Lower estimates correct quickly. Repeating a proposal in the same
    // extraction window gives no reinforcement, even across multiple writes.
    const delta = proposal - current
    return Math.min(99, score(current + delta * (delta < 0 ? 0.45 : gain)))
  }
  return { weight: revise(prior.weight, weight), confidence: revise(visibleFact(prior, scoredAt).confidence, confidence), scoredAt }
}
