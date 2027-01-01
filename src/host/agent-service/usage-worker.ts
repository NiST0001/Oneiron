import { MessageChannel, type MessagePort, parentPort, Worker, workerData } from 'node:worker_threads'
import { UsageLedger } from '../../main/usage-ledger'
import type { UsageLedgerCollector, UsageOverview, UsageOverviewQuery } from '../../shared/usage-overview'

type Options = ConstructorParameters<typeof UsageLedger>[0]
type Roots = Awaited<ReturnType<NonNullable<Options['botSessionRoots']>>>
type Request =
  | { op: 'getDisplayOverview' | 'getSavedOverview' | 'getLiveOverview'; query?: UsageOverviewQuery }
  | { op: 'captureSession'; path: string }
  | { op: 'flush' }
type Command =
  | (Request & { id: number })
  | { op: 'scheduleSession'; path: string }
  | { op: 'setBackgroundCollectionEnabled'; enabled: boolean }
  | { op: 'stopBackgroundCollection' }
  | { op: 'close' }
type Reply =
  | { roots: MessagePort }
  | { id: number; result: UsageOverview | null | void }
  | { id: number; error: Error; code?: string; closeUnknown?: boolean }

/** Re-enter the bundled sidecar without starting its pipe, SDK or bot services. */
export function serveUsageWorker(): void {
  const port = parentPort!
  const ledger = new UsageLedger({ ...workerData, botSessionRoots: workerData.botSessionRoots && (() =>
    new Promise<Roots>(resolve => {
      const { port1, port2 } = new MessageChannel()
      port1.once('message', resolve)
      port.postMessage({ roots: port2 } satisfies Reply, [port2])
    })) })
  // Dispatch immediately in port order. The ledger coalesces scans and owns the
  // write queue; reads and foreground promotion must not wait behind that queue.
  port.on('message', async (command: Command) => {
    switch (command.op) {
      case 'setBackgroundCollectionEnabled': return ledger.setBackgroundCollectionEnabled(command.enabled)
      case 'stopBackgroundCollection': return ledger.stopBackgroundCollection()
      case 'scheduleSession': return ledger.scheduleSession(command.path)
      case 'close': return port.close()
    }
    const { id } = command
    try {
      const result = command.op === 'captureSession' ? await ledger.captureSession(command.path)
        : command.op === 'flush' ? await ledger.flush() : await ledger[command.op](command.query)
      port.postMessage({ id, result } satisfies Reply)
    } catch (cause) {
      // Structured cloning Error drops custom ledger/FD fields.
      const details = cause as { code?: string; closeUnknown?: boolean } | null
      const error = cause instanceof Error ? cause : new Error(String(cause))
      port.postMessage({ id, error, code: details?.code, closeUnknown: details?.closeUnknown } satisfies Reply)
    }
  })
}

export class WorkerUsageLedger implements UsageLedgerCollector {
  private worker?: Worker
  private exit?: Promise<void>
  private closing = false
  private failure?: Error
  private sequence = 0
  private readonly pending = new Map<number, { resolve(value: unknown): void; reject(error: Error): void }>()
  private readonly reads = new Set<Promise<void>>()

  constructor(private readonly entry: string, private readonly options: Options) {}

  private start(): Worker {
    if (this.failure) throw this.failure
    if (this.worker) return this.worker
    const { botSessionRoots, ...paths } = this.options
    const worker = this.worker = new Worker(new URL(this.entry), {
      workerData: { ...paths, botSessionRoots: !!botSessionRoots }
    })
    worker.on('message', (reply: Reply) => {
      if ('roots' in reply) {
        const read = botSessionRoots!().catch(() => ({ paths: [], failed: true })).then(result => {
          reply.roots.postMessage(result)
          reply.roots.close()
        })
        this.reads.add(read)
        void read.finally(() => this.reads.delete(read))
        return
      }
      const request = this.pending.get(reply.id)!
      this.pending.delete(reply.id)
      if ('error' in reply) request.reject(Object.assign(reply.error, { code: reply.code, closeUnknown: reply.closeUnknown }))
      else request.resolve(reply.result)
    })
    worker.once('error', error => { this.failure = error instanceof Error ? error : new Error(String(error)) })
    this.exit = new Promise<void>(resolve => worker.once('exit', code => {
      if (!this.closing || code || this.pending.size) this.failure ??= new Error(`Usage worker exited (${code})`)
      for (const request of this.pending.values()) request.reject(this.failure!)
      this.pending.clear()
      resolve()
    }))
    return worker
  }

  private call<T>(request: Request): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const id = ++this.sequence
      this.start().postMessage({ ...request, id } satisfies Command)
      this.pending.set(id, { resolve: value => resolve(value as T), reject })
    })
  }

  setBackgroundCollectionEnabled(enabled: boolean): void {
    if (enabled || this.worker) this.start().postMessage({ op: 'setBackgroundCollectionEnabled', enabled } satisfies Command)
  }
  stopBackgroundCollection(): void {
    this.worker?.postMessage({ op: 'stopBackgroundCollection' } satisfies Command)
  }
  scheduleSession(path: string): void {
    this.worker?.postMessage({ op: 'scheduleSession', path } satisfies Command)
  }
  captureSession(path: string): Promise<void> { return this.call({ op: 'captureSession', path }) }
  getDisplayOverview(query?: UsageOverviewQuery): Promise<UsageOverview> { return this.call({ op: 'getDisplayOverview', query }) }
  getSavedOverview(query?: UsageOverviewQuery): Promise<UsageOverview | null> { return this.call({ op: 'getSavedOverview', query }) }
  getLiveOverview(query?: UsageOverviewQuery): Promise<UsageOverview | null> { return this.call({ op: 'getLiveOverview', query }) }
  flush(): Promise<void> { return this.worker ? this.call({ op: 'flush' }) : Promise.resolve() }

  /** Called after the service has stopped producers and drained foreground requests. */
  async shutdown(): Promise<void> {
    try { await this.flush() } finally {
      this.closing = true
      this.worker?.postMessage({ op: 'close' } satisfies Command)
      await this.exit
      await Promise.allSettled(this.reads)
    }
    if (this.failure) throw this.failure
  }
}
