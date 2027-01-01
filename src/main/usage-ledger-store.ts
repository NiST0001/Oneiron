import { createHash } from 'node:crypto'
import { constants } from 'node:fs'
import { lstat, mkdir, open } from 'node:fs/promises'
import { DatabaseSync } from 'node:sqlite'
import { dirname, resolve } from 'node:path'
import type { TokenUsage } from '../shared/operations'

export const usageHash = (value: unknown): string => createHash('sha256').update(JSON.stringify(value)).digest('hex')
export const zeroUsage = (): TokenUsage => ({ input: 0, output: 0, cacheRead: 0, cacheWrite: 0, reasoning: 0, total: 0, costUsd: 0 })

export interface LedgerReceipt {
  entry: string
  digest: string
  event?: string
  eventDigest?: string
  source: 'model' | 'tool-summary'
  provider?: string
  modelId?: string
  cwd: string
  at: number
  usage: TokenUsage
}
export interface LedgerSession {
  id: string
  createdAt: number
  cwd: string
  parent?: string
  /** Once established, retain the exact parent even if its old path is reused. */
  parentId?: string
  aliases: { path: string; receipt: string; stamp: string; conflict?: string }[]
  receipts: LedgerReceipt[]
}
export interface LedgerDocument {
  version: 1
  revision: number
  collectedAt: number
  sessions: LedgerSession[]
}
export class UsageLedgerError extends Error {
  constructor(readonly code: 'collection-failed' | 'ledger-locked', readonly cause?: unknown) {
    super('Usage ledger unavailable')
  }
}

const ledgerError = (error: unknown): UsageLedgerError =>
  error instanceof UsageLedgerError ? error : new UsageLedgerError('collection-failed', error)

type Handle = Awaited<ReturnType<typeof open>>
type LedgerFile = { data: LedgerDocument; [field: string]: unknown }
const object = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v)
const hash = (v: unknown): v is string => typeof v === 'string' && /^[a-f0-9]{64}$/.test(v)
const count = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0
const date = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && Math.abs(v) <= 8_640_000_000_000_000
const text = (v: unknown): v is string => typeof v === 'string' && v.length > 0
const fields = ['input', 'output', 'cacheRead', 'cacheWrite', 'reasoning', 'total', 'costUsd'] as const

export function addUsage(target: TokenUsage, value: TokenUsage): void {
  for (const field of fields) {
    const sum = target[field] + value[field]
    if (!Number.isFinite(sum) || (field !== 'costUsd' && !Number.isSafeInteger(sum))) throw new UsageLedgerError('collection-failed')
    target[field] = sum
  }
}

function validUsage(v: unknown): v is TokenUsage {
  return object(v) && fields.every(field => field === 'costUsd'
    ? typeof v[field] === 'number' && Number.isFinite(v[field]) && v[field] >= 0 : count(v[field]))
}

/** Validate required fields and receipt identities while retaining extension fields. */
function validate(v: unknown): asserts v is LedgerDocument {
  if (!object(v) || v.version !== 1
    || !count(v.revision) || !date(v.collectedAt) || !Array.isArray(v.sessions)) throw new UsageLedgerError('collection-failed')
  const sessions = new Set<string>()
  const paths = new Set<string>()
  for (const session of v.sessions) {
    if (!object(session) || !hash(session.id) || sessions.has(session.id) || !date(session.createdAt) || !text(session.cwd)
      || (session.parent !== undefined && !hash(session.parent))
      || (session.parentId !== undefined && (!hash(session.parentId) || session.parent === undefined)) || !Array.isArray(session.aliases)
      || !Array.isArray(session.receipts)) throw new UsageLedgerError('collection-failed')
    sessions.add(session.id)
    for (const alias of session.aliases) {
      if (!object(alias) || !hash(alias.path) || !hash(alias.receipt) || !hash(alias.stamp)
        || (alias.conflict !== undefined && !hash(alias.conflict))
        || paths.has(alias.path)) throw new UsageLedgerError('collection-failed')
      paths.add(alias.path)
    }
    const entries = new Set<string>()
    for (const receipt of session.receipts) {
      if (!object(receipt) || !hash(receipt.entry) || entries.has(receipt.entry) || !hash(receipt.digest) || !date(receipt.at)
        || !text(receipt.cwd) || !validUsage(receipt.usage)
        || (receipt.source !== 'model' && receipt.source !== 'tool-summary')
        || (receipt.source === 'model' && (!text(receipt.provider) || !text(receipt.modelId)))
        || ((receipt.event === undefined) !== (receipt.eventDigest === undefined))
        || (receipt.event !== undefined && (!hash(receipt.event) || !hash(receipt.eventDigest)))) throw new UsageLedgerError('collection-failed')
      entries.add(receipt.entry)
    }
  }
}

/** Pure schema entry for offline migration; no store or filesystem operation. */
export { validate as validateUsageLedgerDocument }

/** Capture a directly owned directory; callers add the SDK root/bucket as needed. */
export async function directoryProof(path: string): Promise<{ path: string; dev: bigint; ino: bigint }[]> {
  path = resolve(path)
  const value = await lstat(path, { bigint: true })
  if (!value.isDirectory() || value.isSymbolicLink()) throw new UsageLedgerError('collection-failed')
  return [{ path, dev: value.dev, ino: value.ino }]
}
export async function checkDirectories(snapshots: Awaited<ReturnType<typeof directoryProof>>): Promise<void> {
  for (const previous of snapshots) {
    const current = await lstat(previous.path, { bigint: true })
    if (!current.isDirectory() || current.isSymbolicLink() || current.dev !== previous.dev || current.ino !== previous.ino) {
      throw new UsageLedgerError('collection-failed')
    }
  }
}

/** Session metadata (including aliases) changes independently of immutable receipt rows. */
class LedgerRows {
  private readonly headers = new Map<string, string>()
  private readonly lengths = new Map<string, number>()
  private readonly receipts
  constructor(private readonly db: DatabaseSync) {
    this.receipts = db.prepare('SELECT body FROM receipts WHERE session = ? ORDER BY rowid')
  }

  load(partial: boolean): LedgerFile | undefined {
    const row = this.db.prepare('SELECT body FROM ledger WHERE id = 1').get()
    if (!row) return
    const file: LedgerFile = JSON.parse(String(row.body))
    for (const row of this.db.prepare('SELECT body FROM sessions ORDER BY rowid').iterate()) {
      const body = String(row.body)
      const session: LedgerSession = { ...JSON.parse(body), receipts: [] }
      this.headers.set(session.id, body)
      file.data.sessions.push(session)
    }
    if (partial) validate(file.data)
    else this.hydrateAll(file.data)
    return file
  }

  hydrate(session: LedgerSession): void {
    if (!this.headers.has(session.id) || this.lengths.has(session.id)) return
    for (const row of this.receipts.iterate(session.id)) session.receipts.push(JSON.parse(String(row.body)))
    this.lengths.set(session.id, session.receipts.length)
  }

  // For a rebuild keep only the current lineage in memory. Modified sessions
  // already hold their new receipts and must remain intact until publication.
  readReceipts(session: LedgerSession): LedgerReceipt[] {
    if (!this.headers.has(session.id) || this.lengths.has(session.id)) return session.receipts
    const receipts: LedgerReceipt[] = []
    for (const row of this.receipts.iterate(session.id)) receipts.push(JSON.parse(String(row.body)))
    validate({ version: 1, revision: 0, collectedAt: 0, sessions: [{ ...session, receipts }] })
    return receipts
  }

  hydrateAll(data: LedgerDocument): void {
    const pending = new Map(data.sessions.filter(s => this.headers.has(s.id) && !this.lengths.has(s.id)).map(s => [s.id, s]))
    if (pending.size) {
      for (const row of this.db.prepare('SELECT session, body FROM receipts ORDER BY rowid').iterate()) {
        const id = String(row.session)
        if (!this.lengths.has(id)) pending.get(id)!.receipts.push(JSON.parse(String(row.body)))
      }
      for (const session of pending.values()) this.lengths.set(session.id, session.receipts.length)
    }
    validate(data)
  }

  releaseBatch(data: LedgerDocument): void {
    for (const { receipts, ...header } of data.sessions) {
      this.headers.set(header.id, JSON.stringify(header))
      receipts.length = 0
    }
    this.lengths.clear()
  }

  save(file: LedgerFile): void {
    validate(file.data)
    const put = this.db.prepare('INSERT INTO sessions(id, body) VALUES (?, ?) ON CONFLICT(id) DO UPDATE SET body = excluded.body')
    const append = this.db.prepare('INSERT INTO receipts(session, entry, body) VALUES (?, ?, ?)')
    for (const { receipts, ...session } of file.data.sessions) {
      const body = JSON.stringify(session)
      if (this.headers.get(session.id) !== body) put.run(session.id, body)
      for (let i = this.lengths.get(session.id) ?? 0; i < receipts.length; i++) {
        const receipt = receipts[i]
        append.run(session.id, receipt.entry, JSON.stringify(receipt))
      }
    }
    const metadata = { ...file, data: { ...file.data, sessions: [] } }
    this.db.prepare('INSERT OR REPLACE INTO ledger(id, body) VALUES (1, ?)').run(JSON.stringify(metadata))
  }
}

export class UsageLedgerStore {
  private readonly path: string
  private readonly database: string
  constructor(path: string) {
    this.path = resolve(path)
    this.database = this.path.replace(/\.json$/, '') + '.sqlite'
  }

  private async legacy(): Promise<LedgerFile> {
    let file: Handle
    try { file = await open(this.path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK) } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return { data: { version: 1, revision: 0, collectedAt: 0, sessions: [] } }
      throw error
    }
    try {
      if (!(await file.stat()).isFile()) throw new UsageLedgerError('collection-failed')
      const envelope: unknown = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(await file.readFile()))
      if (!object(envelope)) throw new UsageLedgerError('collection-failed')
      validate(envelope.data)
      return envelope as LedgerFile
    } finally { await file.close() }
  }

  async readSnapshot<T>(read: (db: DatabaseSync, revision: number, load: () => LedgerDocument, receipts: (session: LedgerSession) => LedgerReceipt[]) => T): Promise<T | null> {
    const file = await lstat(this.database).catch((error: NodeJS.ErrnoException) => {
      if (error.code !== 'ENOENT') throw error
    })
    if (!file?.size) return null
    const db = new DatabaseSync(this.database, { readOnly: true, timeout: 0 })
    try {
      db.exec('BEGIN')
      if (!db.prepare("SELECT 1 FROM sqlite_schema WHERE name='ledger'").get()) return null
      const row = db.prepare('SELECT body FROM ledger WHERE id = 1').get()
      if (!row) return null
      const rows = new LedgerRows(db)
      return read(db, JSON.parse(String(row.body)).data.revision, () => rows.load(true)!.data, session => rows.readReceipts(session))
    } finally { db.close() }
  }

  readPublishedFile(): LedgerFile {
    const db = new DatabaseSync(this.database, { readOnly: true })
    try {
      db.exec('BEGIN')
      const file = new LedgerRows(db).load(false)
      if (!file?.data.revision) throw new UsageLedgerError('collection-failed')
      return file
    } finally { db.close() }
  }

  async readPublished(): Promise<LedgerDocument> {
    const exists = await lstat(this.database).catch((error: NodeJS.ErrnoException) => {
      if (error.code !== 'ENOENT') throw error
    })
    if (exists?.size) return this.readPublishedFile().data
    const { data } = await this.legacy()
    if (!data.revision) throw new UsageLedgerError('collection-failed')
    return data
  }

  async transaction<T>(change: (data: LedgerDocument, hydrate: (session: LedgerSession) => void, database?: DatabaseSync,
    checkpoint?: (verify: () => Promise<void>) => Promise<void>) => Promise<{ value: T; dirty: boolean }>,
    verify?: (value: T) => Promise<void>, partial = false,
    publish?: (db: DatabaseSync, data: LedgerDocument, value: T, read: (session: LedgerSession) => LedgerReceipt[]) => void): Promise<{ data: LedgerDocument; value: T }> {
    const lockPath = `${this.path}.lock`
    let lock: DatabaseSync | undefined
    let db: DatabaseSync | undefined
    try {
      await mkdir(dirname(this.path), { recursive: true, mode: 0o700 })
      // Share the writer slot with older JSON versions during the transition.
      const carrier = await lstat(lockPath, { bigint: true }).catch((error: NodeJS.ErrnoException) => {
        if (error.code !== 'ENOENT') throw error
      })
      if (carrier && (!carrier.isFile() || carrier.size !== 0n)) throw new UsageLedgerError('collection-failed')
      lock = new DatabaseSync(lockPath, { timeout: 0 })
      lock.exec('BEGIN IMMEDIATE')
      db = new DatabaseSync(this.database, { timeout: 0 })
      db.exec(`BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS ledger(id INTEGER PRIMARY KEY, body TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, body TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS receipts(session TEXT NOT NULL, entry TEXT NOT NULL, body TEXT NOT NULL,
          PRIMARY KEY(session, entry));`)
      const rows = new LedgerRows(db)
      const published = rows.load(partial)
      const file = published ?? await this.legacy()
      const { data } = file
      const advance = () => {
        data.revision++
        data.collectedAt = Date.now()
      }
      // Keep the cross-version writer slot while releasing each verified SQLite batch.
      const connection = db
      const { dirty, value } = await change(data, session => rows.hydrate(session), db, async check => {
        advance()
        rows.save(file)
        await check()
        connection.exec('COMMIT; BEGIN IMMEDIATE')
        rows.releaseBatch(data)
      })
      if (dirty) advance()
      publish?.(db, data, value, session => rows.readReceipts(session))
      if (dirty || !published) rows.save(file)
      await verify?.(value)
      db.exec('COMMIT')
      return { data, value }
    } catch (error) {
      if ((error as { errcode?: number })?.errcode === 5) throw new UsageLedgerError('ledger-locked', error)
      throw ledgerError(error)
    } finally {
      // Closing rolls back any uncommitted rows, including an interrupted import.
      try { db?.close() } finally { lock?.close() }
    }
  }
}
