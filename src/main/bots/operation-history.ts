import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

type History = 'memory' | 'wakeup'
const file = (runtime: string, kind: History) => join(runtime, kind + '-history.sqlite')

export function appendHistory(runtime: string, kind: History, at: number, record: object) {
  const db = new DatabaseSync(file(runtime, kind))
  try {
    db.exec('CREATE TABLE IF NOT EXISTS history(id INTEGER PRIMARY KEY, at INTEGER, record TEXT)')
    db.prepare('INSERT INTO history(at,record) VALUES (?,?)').run(at, JSON.stringify(record))
  } finally { db.close() }
}

// A manually retried step may have stopped before producing its own summary.
export function wakeProgress(runtime: string, previousId: string) {
  const path = file(runtime, 'wakeup')
  if (!existsSync(path)) return { previous: undefined, summary: undefined }
  const db = new DatabaseSync(path, { readOnly: true })
  try {
    const query = db.prepare(`SELECT id,at,record FROM history WHERE json_extract(record,'$.planId')=? ORDER BY id DESC LIMIT 1`)
    const step = (id: string) => {
      const row = query.get(id)
      return row && historyEntry(row)
    }
    const previous = step(previousId)
    let progress = previous
    while (progress && !progress.summary && typeof progress.previousId === 'string') {
      progress = step(progress.previousId)
    }
    return { previous, summary: progress?.summary }
  } finally { db.close() }
}

function historyEntry({ id, at, record }: Record<string, unknown>): Record<string, unknown> {
  return { id, at, ...JSON.parse(String(record)) }
}

export function historyPage(runtime: string, kind: History, offset: number, limit: number, planId?: string) {
  const page = { history: true, offset, items: [] as Record<string, unknown>[], hasMore: false }
  const path = file(runtime, kind)
  if (!existsSync(path)) return page
  const db = new DatabaseSync(path, { readOnly: true })
  try {
    const where = planId ? "WHERE json_extract(record,'$.planId')=?" : ''
    const rows = db.prepare(`SELECT id,at,record FROM history ${where} ORDER BY id DESC LIMIT ? OFFSET ?`)
      .all(...(planId ? [planId] : []), limit + 1, offset)
    page.hasMore = rows.length > limit
    page.items = rows.slice(0, limit).map(historyEntry)
    return page
  } finally { db.close() }
}
