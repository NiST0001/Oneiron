import { createHash } from 'node:crypto'
import type { DatabaseSync } from 'node:sqlite'
import type { SessionUsageReceipt, SessionUsageSnapshot } from './session-token-total'

export interface UsagePrefix {
  snapshot: SessionUsageSnapshot
  entries: Map<string, string>
  events: Map<string, string>
  weight: number
  positions?: [number, number][]
}

// The ledger stores hashes, not raw SDK IDs. Recover the IDs from byte ranges in
// the file as its prefix is hashed. The header (including parent path) stays there too.
interface Checkpoint {
  bytes: number
  receipt: string
  total: number
  weight: number
  positions: [number, number][]
  entries: string[]
  events: [string, string][]
  receipts: (Omit<SessionUsageReceipt, 'entryId'> & { index: number })[]
}

const hash = (value: string) => createHash('sha256').update(value).digest('hex')

export function usageCheckpoint(db: DatabaseSync, path: string) {
  const key = hash(path)
  db.exec(`CREATE TABLE IF NOT EXISTS usage_prefix_v1(path TEXT PRIMARY KEY, checksum TEXT NOT NULL, body TEXT NOT NULL)`)
  return {
    load(size: bigint) {
      const row = db.prepare('SELECT checksum, body FROM usage_prefix_v1 WHERE path = ?').get(key)
      if (!row || typeof row.body !== 'string' || hash(row.body) !== row.checksum) return
      const saved: Checkpoint = JSON.parse(row.body)
      if (BigInt(saved.bytes) > size) return
      const header: Buffer[] = []
      let headerDone = false
      const ids: string[] = []
      let part = ''
      return {
        bytes: saved.bytes, receipt: saved.receipt,
        consume(chunk: Buffer, offset: number) {
          if (!headerDone) {
            const end = chunk.indexOf(10)
            headerDone = end !== -1
            header.push(Buffer.from(headerDone ? chunk.subarray(0, end) : chunk))
          }
          while (ids.length < saved.positions.length) {
            const [start, length] = saved.positions[ids.length]
            if (start >= offset + chunk.length) break
            part += chunk.toString('ascii', Math.max(0, start - offset), start + length - offset)
            if (part.length < length) break
            ids.push(part)
            part = ''
          }
        },
        // Only called after verifying the complete prefix on the open descriptor.
        restore(parse: (line: Buffer) => Pick<SessionUsageSnapshot, 'id' | 'cwd' | 'createdAt' | 'parentSession'>): UsagePrefix {
          const { bytes, receipt, total, weight, positions } = saved
          const receipts = saved.receipts.map(({ index, ...item }) => ({ ...item, entryId: ids[index] }))
          return { snapshot: { ...parse(Buffer.concat(header)), bytes, receipt, total, receipts, stamp: '' },
            weight, positions, entries: new Map(ids.map((id, i) => [id, saved.entries[i]])), events: new Map(saved.events) }
        }
      }
    },
    save({ snapshot, entries, events, weight, positions }: UsagePrefix) {
      if (!positions) return
      const { bytes, receipt, total } = snapshot
      const indexes = new Map<string, number>()
      for (const id of entries.keys()) indexes.set(id, indexes.size)
      const saved: Checkpoint = { bytes, receipt, total, weight, positions,
        entries: [...entries.values()], events: [...events],
        receipts: snapshot.receipts.map(({ entryId, ...item }) => ({ ...item, index: indexes.get(entryId)! })) }
      const body = JSON.stringify(saved)
      db.prepare('INSERT OR REPLACE INTO usage_prefix_v1(path, checksum, body) VALUES(?, ?, ?)').run(key, hash(body), body)
    }
  }
}
