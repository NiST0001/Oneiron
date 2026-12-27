import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotTurnEntry } from '../../shared/bots'
import { settleJsonQueue, writeAtomicJson } from '../atomic-json-file'
import { dialogueEntry } from './dialogue'
import { actionEvidence, type Evidence, type WorkerAnswer } from './memory-evidence'
import { readJson } from './repository'

// Keep existing ID lists readable. Only groups need a copy of the ephemeral SDK evidence.
type Pending = string[] | { ids: string[]; workers: WorkerAnswer[]; linkPeers?: string[] } | { entries: BotTurnEntry[]; evidence?: Evidence[]; scope?: string }
const key = (item: Pending) => Array.isArray(item) ? item[0]! : 'ids' in item ? item.ids[0]! : item.entries[0]!.id
const scopeOf = (item: Pending) => !Array.isArray(item) && 'entries' in item ? item.scope : undefined
// Joining changes the scope wrapper, while a replacement turn gets new entries.
const identity = (item: Pending) => !Array.isArray(item) && 'entries' in item ? item.entries : item
interface Batch {
  session: string
  after?: string
  afterTime?: number
  latest?: Record<string, number>
  channels?: Record<string, number>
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
    const dialogue = records.flatMap(entry => dialogueEntry(entry) ?? [])
    if (!Array.isArray(item) && item.linkPeers?.length && dialogue[0]?.role === 'user') dialogue[0].linkPeers = item.linkPeers
    return dialogue
  })
  return { entries, evidence }
}

export function memoryBatch(path: string, cognitive = false, sharedChannels = () => false) {
  let batch: Batch | undefined
  let writing = Promise.resolve(), extracting = Promise.resolve()
  const reserved = new Set<ReturnType<typeof identity>>()
  const cycles = new Set<{ session: string; scope?: string; count: number }>()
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
    groupKeys: string[] = [], extra?: { ids?: string[]; workers?: WorkerAnswer[]; linkPeers?: string[]; evidence?: Evidence[];
      channel?: boolean; scope?: string; shared?: boolean; continuation?: boolean }) {
    const manual = mode === 'manual', requested = mode === 'request' || mode === 'single'
    const deferred = mode === 'defer' || mode === 'single'
    const scope = extra?.scope
    const shared = !scope && (extra?.shared ?? sharedChannels())
    const belongs = (item: Pending) => shared || scopeOf(item) === scope
    // Persist incoming turns even while a previous batch is running. Never hold
    // the journal writer across inference, search or embedding requests.
    const job = await edit(async () => {
      const state = await load(session)
      if (!manual && !turn && !state.pending.length && !(shared && state.channels)) return
      const recent = new Set(groupKeys)
      for (let i = firstRecent; i < branch.length; i++) recent.add(branch[i]!.id)
      let { latest } = state
      // Move both the unfinished cycles and their contents to the main window.
      const joining = shared && state.channels
      let completed = scope ? state.channels?.[scope] ?? 0 : state.completed
      if (joining) for (const count of Object.values(joining)) completed += count
      const pending: Pending[] = []
      let merged = !!joining
      for (const item of state.pending) {
        if (deferred && belongs(item) && !reserved.has(identity(item)) && !recent.has(key(item))) continue
        if (shared && !Array.isArray(item) && 'entries' in item && item.scope) {
          pending.push({ ...item, scope: undefined })
          merged = true
        } else pending.push(item)
      }
      const id = turn?.[0]?.id
      if (turn && id) {
        let fresh = true
        if (id.startsWith('group:')) {
          const split = id.lastIndexOf(':'), room = id.slice(0, split), seq = Number(id.slice(split + 1))
          // Channel delivery already deduplicates by platform message identity.
          // A recovered delivery may have an earlier sequence than the latest reply.
          const prior = pending.findIndex(item => belongs(item) && key(item) === id)
          fresh = extra?.channel ? prior < 0 : seq > (latest?.[room] ?? 0)
          if (fresh && !extra?.channel) latest = { ...latest, [room]: seq }
          const previous = pending[prior]
          const earlier = previous && !Array.isArray(previous) && 'entries' in previous ? previous.evidence : undefined
          const topic = { entries: turn, scope, evidence: earlier ? earlier.concat(extra?.evidence ?? []) : extra?.evidence }
          if (prior >= 0) pending[prior] = topic
          else if (fresh || requested) pending.push(topic)
        } else {
          const ids = extra?.ids ?? turn.map(entry => entry.id)
          pending.push(extra?.workers?.length || extra?.linkPeers?.length
            ? { ids, workers: extra.workers ?? [], linkPeers: extra.linkPeers } : ids)
        }
        if (fresh && !deferred && !extra?.continuation) completed++
      }
      if (turn || merged) {
        const counter = scope ? { channels: { ...state.channels, [scope]: completed } }
          : { completed, channels: shared ? undefined : state.channels }
        await save({ ...state, pending, latest, ...counter })
        if (shared) for (const cycle of cycles) if (cycle.session === session) cycle.scope = undefined
      }
      if (mode === 'defer') return
      // Keep counts on disk until success. Only new work accrues towards the
      // next cycle while an earlier review is running, even after a merge.
      for (const cycle of cycles) if (cycle.session === session && cycle.scope === scope) completed -= cycle.count
      const full = manual || (!deferred && completed >= interval)
      const due = pending.filter(item => belongs(item) && !reserved.has(identity(item)) &&
        (full || (!deferred && !recent.has(key(item))) || (requested && key(item) === id)))
      if (!full && !due.length) return
      const { entries, evidence } = project(due, branch, cognitive)
      const boundary = manual ? { after: branch.at(-1)?.id, afterTime: Date.now() } : undefined
      const processed = new Set(due.map(identity))
      for (const item of processed) reserved.add(item)
      const cycle = { session, scope, count: full ? completed : 0 }
      if (cycle.count) cycles.add(cycle)
      const result = queue(async () => {
        if (entries.length) await extract(entries, requested, evidence, manual ? 'manual' : requested ? 'request' : full ? 'batch' : 'evicted')
        await edit(async () => {
          const current = batch!
          if (current.session !== session) return
          const next = { ...current, ...boundary, pending: current.pending.filter(item => !processed.has(identity(item))) }
          if (cycle.scope && cycle.count) {
            next.channels = { ...current.channels, [cycle.scope]: current.channels![cycle.scope]! - cycle.count }
          } else next.completed -= cycle.count
          await save(next)
          cycles.delete(cycle)
        })
        return entries.length > 0
      }).finally(() => {
        cycles.delete(cycle)
        for (const item of processed) reserved.delete(item)
      })
      return { result }
    })
    return job ? job.result : false
  }
  return Object.assign(run, { start, queue, afterTime: async (session: string) => (await load(session)).afterTime ?? -1,
    hasGroups: async (session: string) => {
      const shared = sharedChannels()
      return (await load(session)).pending.some(item => (shared || !scopeOf(item)) && key(item).startsWith('group:'))
    } })
}
