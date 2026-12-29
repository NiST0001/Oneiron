import { appendHistory, historyPage } from '../operation-history'
import type { BotModel, MemoryChange } from '../../../shared/bots'
import type { ExtractMemory } from './memory-batch'

// Save the finished batch, not the prompt, source images or tool payloads.
export function trackExtraction(runtime: string, model: BotModel | null,
  extract: (...args: Parameters<ExtractMemory>) => Promise<MemoryChange[] | void>,
  warn: (error: unknown) => void): ExtractMemory {
  return async (...args) => {
    const [entries, , , trigger] = args
    const started = Date.now()
    let changes: MemoryChange[] | void = undefined, failure: string | undefined
    try { changes = await extract(...args) }
    catch (error) {
      failure = error instanceof Error ? error.message : String(error)
      throw error
    } finally {
      const at = Date.now()
      const record = { trigger, model, duration: at - started, messages: entries.length,
        turns: trigger === 'wake' ? 1 : entries.filter(entry => entry.role === 'user').length, failure,
        changes: changes?.map(({ operation, content }) => ({ operation, content })) }
      // A history write failure must not enqueue an already committed batch again.
      try {
        appendHistory(runtime, 'memory', at, record)
      } catch (error) { warn(error) }
    }
  }
}

export function extractionPage(runtime: string, offset: number, limit: number) {
  return historyPage(runtime, 'memory', offset, limit)
}
