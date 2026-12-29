import type { Usage } from '@earendil-works/pi-ai'
import type { SubagentResult } from '../../agent/subagents'

// Keep the original group flag values. No samples (0) and an unpriced sample (2) differ.
const KNOWN = 1, UNKNOWN = 2
export type Amount = { tokens: number; cost: number; flags: number }
export type UsageReceipt = { tokens: number; cost?: number | null; partial?: boolean }

export function usageAmount({ tokens, cost, partial }: UsageReceipt): Amount {
  return { tokens, cost: cost ?? 0, flags: cost == null ? UNKNOWN : partial ? KNOWN | UNKNOWN : KNOWN }
}

export function addAmount(total: Amount, delta: Amount) {
  total.tokens += delta.tokens
  total.cost += delta.cost
  total.flags |= delta.flags
}

export function usageTotals({ tokens, cost, flags }: Amount) {
  return { tokens, cost: flags === UNKNOWN ? null : cost, ...(flags === (KNOWN | UNKNOWN) && { partial: true }) }
}

/** Each invocation owns its settled stages. The wire omits an unknown price. */
export function usageMeter() {
  const total = { tokens: 0, cost: 0, flags: 0 }
  return {
    record(sample: Usage, coverage?: SubagentResult['costCoverage']) {
      const cost = coverage !== 'unknown' && Number.isFinite(sample.cost?.total) ? sample.cost.total : undefined
      addAmount(total, usageAmount({ tokens: sample.totalTokens, cost, partial: coverage === 'partial' }))
    },
    get usage() {
      if (!total.flags) return
      const { tokens, cost, partial } = usageTotals(total)
      return { tokens, ...(cost !== null && { cost }), ...(partial && { partial }) }
    }
  }
}

// Both archives accumulate in one upsert. Channels encode coverage as nullable cost + partial.
const increment = `tokens=tokens+excluded.tokens, cost=coalesce(cost+excluded.cost,cost,excluded.cost)`
export const usageUpdate = {
  group: `${increment}, flags=flags|excluded.flags`,
  channel: `${increment}, partial=partial OR excluded.partial OR ((cost IS NULL) <> (excluded.cost IS NULL))`
}
export const usageSum = `coalesce(sum(tokens),0) AS tokens, total(cost) AS cost,
  coalesce(max(flags&${KNOWN})|max(flags&${UNKNOWN}),0) AS flags`
