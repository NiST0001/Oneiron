import { retention } from '../evolution/decay'
import { fadeMotives, type Urge } from './motives'
import { addSource, exposeTopic, isMemorySource, resolveTopic, strengthen, topicKey, topicName, type Interest, type Topic, type TopicEvidence } from './topic'

export interface LegacyTopics {
  interests?: (Interest & { topic: string })[]
  urges?: (Urge & { memoryId?: string })[]
}

// Import the two old lists without replaying events or increasing either strength.
export function importTopics({ interests, urges }: LegacyTopics) {
  const topics = new Map<string, Topic>()
  const get = (name: string) => {
    const key = topicKey(name)
    let row = topics.get(key)
    if (!row) {
      row = { topic: topicName(name), motives: [] }
      topics.set(key, row)
    }
    return row
  }
  for (const { topic, strength, sources = [] } of interests ?? []) {
    const row = get(topic)
    row.interest = { strength: Math.max(row.interest?.strength ?? 0, strength),
      sources: [...new Set([...(row.interest?.sources ?? []), ...sources])] }
  }
  for (const { topic, memoryId, sources, ...motive } of urges ?? []) {
    const ids = addSource(sources ?? [], memoryId)
    get(topic).motives.push({ ...motive, ...(ids.length && { sources: ids }) })
  }
  return [...topics.values()]
}

export function ageTopics(previous: Topic[], hours: number) {
  const decay = retention(hours, 30 * 24), cool = retention(hours, 4)
  const topics: Topic[] = []
  for (const row of previous) {
    const strength = (row.interest?.strength ?? 0) * decay
    const interest = row.interest && strength >= 1 ? { ...row.interest, strength } : undefined
    const motives = fadeMotives(row.motives, hours)
    const saturation = (row.saturation ?? 0) * cool
    if (interest || motives.length) topics.push({ ...row, aliases: row.aliases?.slice(), interest, motives,
      saturation: saturation >= 1 ? saturation : undefined })
  }
  return topics
}

export function recordInterest(topics: Topic[], evidence: TopicEvidence) {
  const row = resolveTopic(topics, evidence)
  if (!row) return
  const prior = row.interest
  const sources = addSource(prior?.sources ?? [], evidence.id)
  if (sources !== prior?.sources) {
    exposeTopic(row, evidence.id)
    row.interest = { sources, strength: prior ? strengthen(prior.strength, 0.18) : 15 }
  }
  return row
}

const strongest = (a: { strength: number }, b: { strength: number }) => b.strength - a.strength
export function interestsOf(topics: Topic[]) {
  return topics.flatMap(row => row.interest ? [{ row, topic: row.topic, ...row.interest }] : []).sort(strongest)
}

export function urgesOf(topics: Topic[], local = false): Urge[] {
  return topics.flatMap(({ topic, motives }) => motives.map(({ localName, sources, progress, ...m }) => {
    const memories = sources?.filter(isMemorySource)
    return { topic: local && localName ? localName : topic, ...m, ...(!local && progress && { progress }), ...(memories?.length && { sources: memories }) }
  })).sort(strongest)
}

// The private review can follow evidence in either direction. Only direct interest
// evidence counts toward the two-source threshold; individual motives keep their own scope.
export function topicMemories(row: Topic) {
  const ids = new Set(row.interest?.sources)
  for (const motive of row.motives) for (const id of motive.sources ?? []) ids.add(id)
  return [...ids].filter(isMemorySource)
}

export function relatedTopics(topics: Topic[], memories: { id: string }[]) {
  const recalled = new Set(memories.map(m => m.id))
  return new Set(topics.filter(row => topicMemories(row).some(id => recalled.has(id))))
}
