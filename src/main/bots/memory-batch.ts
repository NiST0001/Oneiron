import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotTurnEntry } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import { dialogueEntry } from './dialogue'
import { readJson } from './repository'

// Store only SDK identities. Early eviction consumes a prefix without moving
// the next regular boundary (e.g. turns 32, 64, ...).
interface Batch {
  session: string
  after?: string
  completed: number
  pending: string[][]
}

export function memoryBatch(path: string) {
  let batch: Batch | undefined
  async function load(session: string) {
    batch ??= await readJson(path, { session, completed: 0, pending: [] })
    if (batch.session !== session) batch = { session, completed: 0, pending: [] }
    return batch
  }
  async function save(next: Batch) {
    await writeAtomicJson(path, next)
    batch = next
  }
  async function start(session: string, branch: SessionEntry[]) {
    const { after } = await load(session)
    return after ? branch.findLastIndex(e => e.id === after) + 1 : 0
  }
  async function run(session: string, branch: SessionEntry[], firstRecent: number, interval: number,
    extract: (entries: BotTurnEntry[], requested: boolean) => Promise<void>, turn?: BotTurnEntry[],
    mode: 'auto' | 'request' | 'manual' | 'defer' = 'auto') {
    const batch = await load(session)
    const manual = mode === 'manual'
    if (!manual && !turn && !batch.pending.length) return false
    const recent = new Set(branch.slice(firstRecent).map(entry => entry.id))
    if (mode === 'defer') {
      // With the periodic trigger off, retain unreviewed recent turns for /compact.
      const pending = batch.pending.filter(ids => recent.has(ids[0]!))
      if (turn) pending.push(turn.map(entry => entry.id))
      await save({ ...batch, pending })
      return false
    }
    if (turn) {
      batch.pending.push(turn.map(entry => entry.id))
      batch.completed++
      await writeAtomicJson(path, batch)
    }
    const full = manual || batch.completed >= interval
    // A request adds the current turn to the same extraction, without moving the regular boundary.
    const requested = mode === 'request'
    const due = full ? batch.pending : batch.pending.filter(ids =>
      !recent.has(ids[0]!) || (requested && ids[0] === turn?.[0]?.id))
    if (!manual && !due.length) return false
    const ids = new Set(due.flat())
    const entries: BotTurnEntry[] = []
    for (const entry of branch) {
      if (!ids.has(entry.id)) continue
      const message = dialogueEntry(entry)
      if (message) entries.push(message)
    }
    if (entries.length) await extract(entries, requested)
    if (manual) {
      await save({ session, after: branch.at(-1)?.id, completed: 0, pending: [] })
    } else {
      await save({ ...batch, pending: batch.pending.filter(turn => !ids.has(turn[0]!)),
        completed: full ? 0 : batch.completed })
    }
    return entries.length > 0
  }
  return Object.assign(run, { start })
}
