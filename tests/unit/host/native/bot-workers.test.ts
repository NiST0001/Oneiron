import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { it, expect, vi } from 'vitest'
import { SessionManager } from '@earendil-works/pi-coding-agent'
import { emptyUsage } from '../../../../src/main/agent/subagents'
import { managedSessions } from '../../../../src/main/bots/action/workers'
import { botStoragePaths } from '../../../../src/main/bots/storage-layout'
import type { Bot, BotChannel, WorkerRecord } from '../../../../src/shared/bots'

it('restores only the indexed worker answer and retires it after a failed continuation', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-worker-'))
  const records: Record<string, WorkerRecord> = {}
  const call: BotChannel = async op => {
    if (op.action === 'workers') return structuredClone(records)
    if (op.action === 'worker.save') records[op.session] = structuredClone(op.worker)
  }
  const bot = { cwd: root, model: { provider: 'test', id: 'worker' }, settings: { workerProfile: { mode: 'auto' }, workerMaxTurns: 7, stageMaxTurns: 2 } } as Bot
  const append = (manager: SessionManager, text: string) => manager.appendMessage({
    role: 'assistant', content: [{ type: 'text', text }], stopReason: 'stop', timestamp: Date.now()
  } as Parameters<SessionManager['appendMessage']>[0])
  const meter = vi.fn(), done = vi.fn()
  const usage = { ...emptyUsage(), input: 5, totalTokens: 5 }
  async function open() {
    const workers = managedSessions(botStoragePaths(root), call, () => bot, () => ({ getModel: () => undefined } as never), async (task, _signal, _progress, limits) => {
      expect(limits?.maxTurns).toBe(7)
      if (task.task === 'throw') throw new Error('startup failed')
      if (task.task === 'fail') return { name: task.name, status: 'failed', text: 'prompt failed' }
      append(task.workerSession!, 'original answer')
      return { name: task.name, status: 'completed', text: 'original answer', usage }
    }, async () => '', () => ({ progress() {}, done }))
    workers.setUsageSink(meter)
    await workers.beginTurn()
    return async (operation: string, session?: string, message?: string) => {
      const reply = await workers.tool.execute('call', { operation, session, message }, undefined, undefined, {} as never)
      return JSON.parse((reply.content[0] as { text: string }).text)
    }
  }
  try {
    let execute = await open()
    const { session, runId } = await execute('create', undefined, 'first')
    await execute('result', session)
    expect(meter).toHaveBeenCalledExactlyOnceWith({ provider: 'test', model: 'worker', usage })
    expect(done).toHaveBeenCalledExactlyOnceWith('completed', [usage], undefined, 'original answer')
    expect(JSON.stringify(records)).not.toContain('original answer')
    append(SessionManager.open(records[session]!.path!), 'later answer')
    execute = await open()
    expect(await execute('result', session)).toMatchObject({ runId, state: 'completed', output: 'original answer' })
    for (const message of ['fail', 'throw']) {
      const next = await execute('send', session, message)
      await execute('result', session)
      execute = await open()
      expect(await execute('result', session)).toMatchObject({ runId: next.runId, state: 'failed', output: '' })
    }
  } finally { await rm(root, { recursive: true, force: true }) }
})
