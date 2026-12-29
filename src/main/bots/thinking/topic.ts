import type { Motive } from './motives'

export interface TopicHint { topic?: string; sameAs?: string }
export interface TopicEvidence extends TopicHint { id: string }
export interface Interest { strength: number; sources: string[] }
export interface Topic {
  topic: string
  aliases?: string[]
  interest?: Interest
  saturation?: number
  motives: Motive[]
}

export const topicName = (value?: string) => typeof value === 'string' ? value.trim().replace(/\s+/g, ' ') : ''
export const topicKey = (value?: string) => topicName(value).toLowerCase()

// Canonical names win over aliases. A hint may name a new alias, never merge two established topics.
export function resolveTopic(topics: Topic[], hint: TopicHint) {
  const label = topicName(hint.topic), key = topicKey(label), alias = topicKey(hint.sameAs)
  const find = (key: string) => key ? topics.find(t => topicKey(t.topic) === key) ??
    topics.find(t => t.aliases?.some(a => topicKey(a) === key)) : undefined
  const existing = find(key)
  const match = existing ?? find(alias)
  if (match) {
    if (label && !existing) (match.aliases ??= []).push(label)
    return match
  }
  if (!label) return
  const created: Topic = { topic: label, motives: [] }
  topics.push(created)
  return created
}

export function memoryTopic(memories: { id: string }[], hint?: TopicHint & { memoryId?: string }): TopicEvidence | undefined {
  if (!hint) return
  const source = memories.find(item => item.id === hint.memoryId)
  if (source) return { topic: hint.topic, sameAs: hint.sameAs, id: source.id }
}

// Memory IDs remain usable as vector anchors. Chat evidence has its own namespace.
const messagePrefix = 'message:'
export const messageSource = (id: string) => messagePrefix + id
export const isMemorySource = (id: string) => !id.startsWith(messagePrefix)
export const addSource = (sources: string[], id?: string) => id && !sources.includes(id) ? [...sources, id] : sources
export const strengthen = (strength: number, gain: number) => strength + (100 - strength) * gain

export const established = (interest: Interest) => interest.sources.length > 1

// A shared source can support interest and several motives, but refreshes exposure just once.
export function exposeTopic(row: Topic, source?: string) {
  if (!source || row.interest?.sources.includes(source) || row.motives.some(m => m.sources?.includes(source))) return
  row.saturation = strengthen(row.saturation ?? 0, 0.3)
}

export const novelty = (row: Topic) => 1 - (row.saturation ?? 0) / 125
