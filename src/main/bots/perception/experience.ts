import type { SessionEntry } from '@earendil-works/pi-coding-agent'
import type { BotTurnEntry } from '../../../shared/bots'
import { dialogueEntry } from './dialogue'
import { actionEvidence, type Evidence, type WorkerAnswer } from '../feedback/memory-evidence'

// Keep existing ID lists readable. Only groups need a copy of the ephemeral SDK evidence.
export type Pending = string[] | { ids: string[]; workers: WorkerAnswer[]; linkPeers?: string[] } | { entries: BotTurnEntry[]; evidence?: Evidence[]; scope?: string }
export const experienceId = (item: Pending) => Array.isArray(item) ? item[0]! : 'ids' in item ? item.ids[0]! : item.entries[0]!.id

function readDialogue(records: SessionEntry[]) {
  return records.flatMap(entry => dialogueEntry(entry) ?? [])
}

// Keep private sessions by reference. Temporary group and wake sessions close after the action.
export function privateExperience(records: SessionEntry[], workers: WorkerAnswer[], linkPeers: string[]) {
  const first = records.findIndex(e => e.type === 'message' && e.message.role === 'user')
  const source = first < 0 ? [] : records.slice(first)
  const entries = readDialogue(source)
  return {
    entries, users: entries.filter(e => e.role === 'user'),
    references: () => ({ ids: source.filter(e => e.type === 'message').map(e => e.id), workers: workers.slice(), linkPeers })
  }
}

export function conversation(input: BotTurnEntry, id: string, text?: string): BotTurnEntry[] {
  return text ? [input, { id, parentId: input.id, role: 'assistant', text }] : [input]
}

export function groupEvidence(input: BotTurnEntry, records: SessionEntry[], external?: boolean) {
  const items = actionEvidence(input.id, records)
  return external ? items.filter(item => item.kind !== 'image') : items
}

export function wakeExperience(id: string, record: { intent: string; summary?: string; message?: string },
  records: SessionEntry[], workers: WorkerAnswer[]) {
  const text = JSON.stringify({ wakeIntent: record.intent, summary: record.summary, message: record.message })
  const entries: BotTurnEntry[] = [{ id, parentId: null, role: 'assistant', text }]
  return { entries, evidence: actionEvidence(id, records, workers) }
}

export function experienceBatch(due: Pending[], branch: SessionEntry[], cognitive: boolean) {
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
    const id = experienceId(item)
    if (cognitive && byId.has(id)) {
      evidence.push(...actionEvidence(id, records, Array.isArray(item) ? [] : item.workers))
    }
    const dialogue = readDialogue(records)
    if (!Array.isArray(item) && item.linkPeers?.length && dialogue[0]?.role === 'user') dialogue[0].linkPeers = item.linkPeers
    return dialogue
  })
  return { entries, evidence }
}
