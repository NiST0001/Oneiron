// A chat keeps its order through delivery. Shared cognition gathers independent
// chat lanes in the permanent session; other modes serialize inference by bot.
export class ChannelScheduler {
  private tails = new Map<string, Promise<void>>()

  async run<T>(key: string, signal: AbortSignal, work: (waited: boolean) => Promise<T>): Promise<T> {
    const previous = this.tails.get(key)
    let release!: () => void
    const done = new Promise<void>(resolve => { release = resolve })
    const tail = previous ? previous.then(() => done) : done
    this.tails.set(key, tail)
    void tail.then(() => { if (this.tails.get(key) === tail) this.tails.delete(key) })
    try {
      if (previous && !signal.aborted) {
        let cancel!: () => void
        const cancelled = new Promise<void>(resolve => { cancel = resolve })
        signal.addEventListener('abort', cancel, { once: true })
        try { await Promise.race([previous, cancelled]) }
        finally { signal.removeEventListener('abort', cancel) }
      }
      signal.throwIfAborted()
      return await work(!!previous)
    } finally { release() }
  }
}
