import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotTurnEntry } from '../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../atomic-json-file'
import { dialogueEntry } from './dialogue'
import { actionEvidence, type Evidence, type WorkerAnswer } from './memory-evidence'
import { readJson } from './repository'

// Keep existing ID lists readable. Only groups need a copy of the ephemeral SDK evidence.
type Pending = string[] | { ids: string[]; workers: WorkerAnswer[] } | { entries: BotTurnEntry[]; evidence?: Evidence[] }
const key = (item: Pending) => Array.isArray(item) ? item[0]! : 'ids' in item ? item.ids[0]! : item.entries[0]!.id
interface Batch {
  session: string
  after?: string
  afterTime?: number
  latest?: Record<string, number>
  completed: number
  pending: Pending[]
}
export type ExtractMemory = (entries: BotTurnEntry[], requested: boolean, evidence: Evidence[],
  trigger: 'batch' | 'request' | 'manual' | 'evicted' | 'wake') => Promise<void>

function project(due: Pending[], branch: SessionEntry[], cognitive: boolean) {
  const ids = new Set(due.flatMap(item => Array.isArray(item) ? item : 'ids' in item ? item.ids : []))
  const byId = new Map<string, SessionEntry>()
  if (ids.size) for (const entry of branch) if (ids.has(entry.id)) byId.set(entry.id, entry)
  const evidence: Evidence[] = []
  const entries = due.flatMap(item => {
    if (!Array.isArray(item) && 'entries' in item) {
      if (cognitive && item.evidence) evidence.push(...item.evidence)
      return item.entries
    }
    const records = (Array.isArray(item) ? item : item.ids).flatMap(id => byId.get(id) ?? [])
    if (cognitive && byId.has(key(item))) {
      evidence.push(...actionEvidence(key(item), records, Array.isArray(item) ? [] : item.workers))
    }
    return records.flatMap(entry => dialogueEntry(entry) ?? [])
  })
  return { entries, evidence }
}

export function memoryBatch(path: string, cognitive = false) {
  let batch: Batch | undefined
  let writing = Promise.resolve(), extracting = Promise.resolve()
  const reserved = new Set<Pending>()
  function queue(work: () => Promise<boolean>) {
    const result = extracting.then(work)
    extracting = settleJsonQueue(result)
    return result
  }
  function edit<T>(work: () => Promise<T>) {
    const result = writing.then(work)
    writing = settleJsonQueue(result)
    return result
  }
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
    extract: ExtractMemory, turn?: BotTurnEntry[], mode: 'auto' | 'request' | 'manual' | 'defer' | 'single' = 'auto',
    groupKeys: string[] = [], extra?: { ids?: string[]; workers?: WorkerAnswer[]; evidence?: Evidence[] }) {
    const manual = mode === 'manual', requested = mode === 'request' || mode === 'single'
    const deferred = mode === 'defer' || mode === 'single'
    // Persist incoming turns even while a previous batch is running. Never hold
    // the journal writer across inference, search or embedding requests.
    const job = await edit(async () => {
      const state = await load(session)
      if (!manual && !turn && !state.pending.length) return
      const recent = new Set(groupKeys)
      for (let i = firstRecent; i < branch.length; i++) recent.add(branch[i]!.id)
      let { completed, latest } = state
      const pending = deferred ? state.pending.filter(item => reserved.has(item) || recent.has(key(item))) : [...state.pending]
      const id = turn?.[0]?.id
      if (turn && id) {
        let fresh = true
        if (id.startsWith('group:')) {
          const split = id.lastIndexOf(':'), room = id.slice(0, split), seq = Number(id.slice(split + 1))
          fresh = seq > (latest?.[room] ?? 0)
          if (fresh) latest = { ...latest, [room]: seq }
          const prior = pending.findIndex(item => key(item) === id)
          const previous = pending[prior]
          const earlier = previous && !Array.isArray(previous) && 'entries' in previous ? previous.evidence : undefined
          const topic = { entries: turn, evidence: earlier ? earlier.concat(extra?.evidence ?? []) : extra?.evidence }
          if (prior >= 0) pending[prior] = topic
          else if (fresh || requested) pending.push(topic)
        } else {
          const ids = extra?.ids ?? turn.map(entry => entry.id)
          pending.push(extra?.workers?.length ? { ids, workers: extra.workers } : ids)
        }
        if (fresh && !deferred) completed++
      }
      const full = manual || (!deferred && completed >= interval)
      if (turn) await save({ ...state, pending, completed: full ? 0 : completed, latest })
      if (mode === 'defer') return
      const due = pending.filter(item => !reserved.has(item) &&
        (full || (!deferred && !recent.has(key(item))) || (requested && key(item) === id)))
      if (!manual && !due.length) return
      const { entries, evidence } = project(due, branch, cognitive)
      for (const item of due) reserved.add(item)
      const result = queue(async () => {
        if (entries.length) await extract(entries, requested, evidence, manual ? 'manual' : requested ? 'request' : full ? 'batch' : 'evicted')
        await edit(async () => {
          const current = batch!
          if (current.session !== session) return
          if (manual) return save({ session, after: branch.at(-1)?.id, afterTime: Date.now(), completed: 0, pending: [] })
          const processed = new Set(due)
          await save({ ...current, pending: current.pending.filter(item => !processed.has(item)) })
        })
        return entries.length > 0
      }).finally(() => { for (const item of due) reserved.delete(item) })
      return { result }
    })
    return job ? job.result : false
  }
  return Object.assign(run, { start, queue, afterTime: async (session: string) => (await load(session)).afterTime ?? -1,
    hasGroups: async (session: string) => (await load(session)).pending.some(item => key(item).startsWith('group:')) })
}
