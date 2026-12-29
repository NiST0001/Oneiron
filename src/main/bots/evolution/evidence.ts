import type { BotChannel, BotTurnEntry, Fact, MemoryChange, PeopleUpdate } from '../../../shared/bots'
import { memoryPeers } from '../thinking/people'

export interface ExtractionObservation { entryId: string; contacts: PeopleUpdate }
export type Discovery = PeopleUpdate & { memoryId: string }
export interface Refinement { keepId: string; content: string; mergeIds: string[] }

// The store records one observation per source. Collect all people and links before sending it.
function groupObservations(items: ExtractionObservation[]) {
  const groups = new Map<string, Required<PeopleUpdate>>()
  for (const { entryId: id, contacts } of items) {
    if (!contacts) continue
    const group: Required<PeopleUpdate> = groups.get(id) ?? { people: [], links: [] }
    if (Array.isArray(contacts.people)) for (const person of contacts.people) group.people.push(person)
    if (Array.isArray(contacts.links)) for (const link of contacts.links) group.links.push(link)
    groups.set(id, group)
  }
  return groups
}

async function observe(call: BotChannel, entry: BotTurnEntry | Fact, update: PeopleUpdate) {
  if ('revision' in entry) {
    const peers = memoryPeers(entry.content)
    return call({ action: 'people', update, source: { memory: entry.id, revision: entry.revision,
      evidenceAt: entry.evidenceAt ?? undefined, ...(peers.length && { peers }) } })
  }
  return call({ action: 'people', update, source: { extraction: entry.id, evidenceAt: entry.time,
    peers: entry.peers, linkPeers: entry.linkPeers } })
}

export async function observeMemories(call: BotChannel, memories: Fact[], contacts: Discovery | Discovery[], idle: () => boolean) {
  const discoveries = Array.isArray(contacts) ? contacts : [contacts]
  const groups = groupObservations(discoveries.map(item => ({ entryId: item?.memoryId, contacts: item })))
  for (const fact of memories) {
    const update = groups.get(fact.id)
    if (update && idle()) await observe(call, fact, update)
  }
}

async function commit(call: BotChannel, changes: MemoryChange[], evidence: { evidenceAt?: number } | { sources: Pick<Fact, 'id' | 'revision'>[] }) {
  if (changes.length) await call({ action: 'commit', changes, ...evidence })
}

export async function commitExtraction(call: BotChannel, turn: BotTurnEntry[], changes: MemoryChange[], observations: ExtractionObservation[], signal: AbortSignal) {
  const inputs = turn.filter(entry => entry.role === 'user')
  const evidence = new Map(inputs.map(entry => [entry.id, entry]))
  for (const [id, update] of groupObservations(observations)) {
    const entry = evidence.get(id)
    if (!entry) continue
    signal.throwIfAborted()
    await observe(call, entry, update)
  }
  signal.throwIfAborted()
  // The model may combine several turns. Use the oldest contributing window boundary.
  const evidenceAt = inputs.length && inputs.every(entry => entry.time != null)
    ? inputs.reduce((first, entry) => Math.min(first, entry.time!), Infinity) : undefined
  await commit(call, changes, { evidenceAt })
  return changes
}

export async function refine(call: BotChannel, memories: Fact[], groups: Refinement[]) {
  const merged: string[][] = []
  const remaining = new Map(memories.map(m => [m.id, m]))
  const changes: MemoryChange[] = []
  const sources: Pick<Fact, 'id' | 'revision'>[] = []
  for (const group of groups) {
    const keep = remaining.get(group.keepId)
    const content = group.content?.trim()
    if (!keep || !content) continue
    remaining.delete(keep.id)
    sources.push({ id: keep.id, revision: keep.revision })
    if (content !== keep.content) changes.push({ operation: 'update', id: keep.id, content,
      weight: keep.weight, confidence: keep.confidence })
    const aliases = [keep.id]
    for (const id of group.mergeIds ?? []) {
      const duplicate = remaining.get(id)
      if (!duplicate) continue
      aliases.push(id)
      remaining.delete(id)
      sources.push({ id, revision: duplicate.revision })
      changes.push({ operation: 'forget', id, weight: 0, content: duplicate.content, confidence: duplicate.confidence })
    }
    if (aliases.length > 1) merged.push(aliases)
  }
  await commit(call, changes, { sources })
  return merged
}
