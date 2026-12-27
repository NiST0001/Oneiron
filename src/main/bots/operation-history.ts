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

export function historyPage(runtime: string, kind: History, offset: number, limit: number) {
  const page = { history: true, offset, items: [] as Record<string, unknown>[], hasMore: false }
  const path = file(runtime, kind)
  if (!existsSync(path)) return page
  const db = new DatabaseSync(path, { readOnly: true })
  try {
    const rows = db.prepare('SELECT id,at,record FROM history ORDER BY id DESC LIMIT ? OFFSET ?').all(limit + 1, offset)
    page.hasMore = rows.length > limit
    page.items = rows.slice(0, limit).map(({ id, at, record }) => ({ id, at, ...JSON.parse(String(record)) }))
    return page
  } finally { db.close() }
}
