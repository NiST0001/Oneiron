import { settleJsonQueue } from '../../../main/atomic-json-file'
import type { ScheduleExport } from '../../../main/creation/render/delivery'
import { parallelSnapshot } from '../../../main/creation/workspace/operations'

export class CreationQueue {
  private tail = Promise.resolve()
  private encoding = Promise.resolve()
  private proxies = Promise.resolve()
  private readonly background = new Set<Promise<void>>()

  drain() { return Promise.all([this.tail, ...this.background]) }

  write<T>(run: () => Promise<T>) {
    const result = this.tail.then(run)
    this.tail = settleJsonQueue(result)
    return result
  }

  private track<T>(result: Promise<T>, release?: () => void) {
    const done = settleJsonQueue(result)
    this.background.add(done)
    void done.then(() => {
      release?.() // also release the editing lane if preparation failed
      this.background.delete(done)
    })
    return result
  }

  enqueue<T>(op: string, actor: boolean, run: (schedule?: ScheduleExport) => Promise<T>) {
    // Proxy builds publish only versioned cache files. Keep cache mutations ordered
    // without holding the editing lane through FFmpeg.
    if (op === 'proxies.build' && !actor) {
      const result = Promise.all([this.tail, this.proxies]).then(() => run())
      this.proxies = settleJsonQueue(result)
      return this.track(result)
    }
    if (op === 'proxies.clear' || op === 'proxies.build' || op === 'relocate') {
      this.tail = Promise.all([this.tail, this.proxies]).then(() => {})
    }
    if (parallelSnapshot(op, actor)) return this.track(this.tail.then(() => run()))
    if (op === 'configure' || op === 'deleteProject') {
      this.tail = this.drain().then(() => {})
    }
    if (op !== 'render' && op !== 'render.batch') return this.write(() => run())

    // Preparation owns the project queue until every input has been pinned.
    // The request itself stays tracked through encoding and input cleanup.
    let release!: () => void
    const prepared = new Promise<void>(resolve => { release = resolve })
    const result = this.tail.then(() => run(encode => {
      const delivery = this.encoding.then(encode)
      this.encoding = settleJsonQueue(delivery)
      release()
      return delivery
    }))
    this.tail = prepared
    return this.track(result, release)
  }
}
