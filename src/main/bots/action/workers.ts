import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { randomUUID } from 'node:crypto'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { defineTool, SessionManager, type ModelRuntime } from '@earendil-works/pi-coding-agent'
import { contentText, getSupportedThinkingLevels } from '@earendil-works/pi-ai'
import { Type } from 'typebox'
import { SUBAGENT_THINKING_LEVELS } from '../../../shared/subagents'
import { botThinkingLevel, type Bot, type BotChannel, type WorkerRecord } from '../../../shared/bots'
import type { SubagentResult } from '../../agent/subagents'
import { registerLocalModels } from '../local-models'
import { childExecution, type ChildRunner, type ChildUsage, type StartRun } from '../runtime/execution'
import type { BotPaths } from '../storage-layout'

interface Run { controller: AbortController; work: Promise<SubagentResult> }

export function managedSessions(paths: BotPaths, call: BotChannel, profile: () => Bot, models: () => ModelRuntime,
  run: ChildRunner, preparePlugins: () => Promise<string>, start: StartRun) {
  const active = new Map<string, Run>()
  const results: import('../feedback/memory-evidence').WorkerAnswer[] = []
  const latest = new Map<string, SubagentResult>()
  let saved: Record<string, WorkerRecord>
  let onUsage: (usage: ChildUsage) => void
  let writing = Promise.resolve()
  const save = (session: string) => writing = writing.catch(() => {}).then(async () => {
    await call({ action: 'worker.save', session, worker: saved[session]! })
  })
  const result = (value: object) => ({ content: [{ type: 'text' as const, text: JSON.stringify(value) }], details: {} })
  async function beginTurn() {
    results.length = 0
    saved ??= await call({ action: 'workers' }) as Record<string, WorkerRecord>
  }
  const tool = defineTool({
    name: ONEIRON_TOOLS.sessions, label: '工作代理',
    description: 'Delegate tasks to persistent workers with separate histories. create accepts an initial message, send continues a session, result waits for its answer, stop cancels and end retires it. Collect results before replying. models lists choices in auto mode.',
    parameters: Type.Object({ operation: Type.Union(['list','models','create','send','result','stop','end'].map(s => Type.Literal(s))),
      session: Type.Optional(Type.String()), message: Type.Optional(Type.String()),
      model: Type.Optional(Type.Object({ provider: Type.String(), id: Type.String() })),
      thinkingLevel: Type.Optional(Type.Union(SUBAGENT_THINKING_LEVELS.map(level => Type.Literal(level)))) }),
    async execute(_id, input, signal) {
      const { operation: action, message } = input, bot = profile(), config = bot.settings.workerProfile
      if (action === 'list') return result({ sessions: Object.entries(saved).filter(([, w]) => !w.ended)
        .map(([session, w]) => ({ session, model: w.model, thinkingLevel: w.thinkingLevel, running: active.has(session) })) })
      if (action === 'models') return result({ models: config.mode === 'auto'
        ? models().getAvailableSnapshot().map(model => ({ provider: model.provider, id: model.id, thinkingLevels: getSupportedThinkingLevels(model) }))
        : [config.model ?? bot.model] })
      const id = action === 'create' ? randomUUID() : input.session!
      if (action === 'create') {
        saved[id] = { model: (config.mode === 'auto' ? input.model : config.model) ?? bot.model,
          thinkingLevel: config.mode === 'auto' ? input.thinkingLevel ?? null : botThinkingLevel(bot.settings, 'worker') }
        await save(id)
        if (!message) return result({ session: id, status: 'idle' })
      }
      const worker = saved[id]
      if (!worker || worker.ended) throw new Error('工作会话已结束或不存在')
      const pending = active.get(id)
      if (action === 'stop' || action === 'end') {
        pending?.controller.abort()
        await pending?.work
        if (action === 'end') { worker.ended = true; await save(id) }
        return result({ session: id, status: action === 'end' ? 'closed' : 'idle' })
      }
      if (action === 'result') {
        const abort = () => pending?.controller.abort()
        signal?.addEventListener('abort', abort, { once: true })
        try {
          const reply = pending ? await pending.work : latest.get(id)
          if (reply) return result({ session: id, status: 'settled', runId: worker.runId, state: reply.status, output: reply.text })
          if (!worker.result) return result({ session: id, status: 'idle' })
          const { state, entryId } = worker.result
          const entry = entryId && worker.path && SessionManager.open(worker.path).getEntry(entryId)
          const output = entry && entry.type === 'message' && entry.message.role === 'assistant'
            ? entry.message.errorMessage || (entry.message.stopReason === 'length' ? '达到输出长度上限'
              : state === 'completed' ? contentText(entry.message.content, '') : '') : ''
          return result({ session: id, status: 'settled', runId: worker.runId, state, output })
        } finally { signal?.removeEventListener('abort', abort) }
      }
      if (pending) throw new Error('工作会话正在运行')
      if (!message) throw new Error('请提供工作内容')
      const controller = new AbortController()
      worker.runId = randomUUID()
      const execution = childExecution(run, start, bot.settings, { role: 'worker', task: message, session: id,
        runId: worker.runId, model: worker.model, thinkingLevel: worker.thinkingLevel })
      let entryId: string | undefined
      const failed = (error: unknown): SubagentResult => ({ name: id, status: 'failed', text: String(error) })
      const work = (async () => {
        const dir = join(paths.sessions, 'work', id)
        await mkdir(dir, { recursive: true })
        const manager = worker.path ? SessionManager.open(worker.path, dir) : SessionManager.create(bot.cwd, dir)
        await registerLocalModels(models(), [worker.model])
        const model = worker.model && models().getModel(worker.model.provider, worker.model.id)
        if (model) worker.thinkingLevel ??= getSupportedThinkingLevels(model)[0]
        const before = manager.getLeafId()
        const reply = await execution.invoke({ name: id, task: message, workerSession: manager,
          workerPrompt: `Bot coding workspace: ${bot.cwd}. Personal toolbox: ${join(paths.files, 'tools')}. Linked code projects: ${JSON.stringify(bot.projects)}. Follow the assigned task and report the result.`,
          workerPlugins: await preparePlugins() }, controller.signal)
        execution.record(reply, onUsage)
        // Only the final message appended by this run can supply its persisted answer.
        let cursor = manager.getLeafId()
        while (cursor && cursor !== before) {
          const entry = manager.getEntry(cursor)!
          if (entry.type === 'message') {
            worker.path = manager.getSessionFile()
            if (entry.message.role === 'assistant' && entry.message.stopReason !== 'toolUse') entryId = entry.id
            break
          }
          cursor = entry.parentId
        }
        return reply
      })().catch(failed).then(async reply => {
        worker.result = { state: reply.status, entryId }
        await save(id)
        return reply
      }).catch(failed)
      active.set(id, { controller, work })
      void work.then(reply => {
        execution.finish(reply, reply.status === 'completed' ? reply.text : undefined)
        active.delete(id)
        latest.set(id, reply)
        results.push({ session: id, status: reply.status, text: reply.text })
      })
      return result({ session: id, status: 'submitted', runId: worker.runId })
    }
  })
  function abort() {
    for (const entry of active.values()) entry.controller.abort()
  }
  return { tool, results, beginTurn, abort,
    setUsageSink(sink: typeof onUsage) { onUsage = sink },
    async close() {
      const runs = [...active.values()]
      abort()
      await Promise.allSettled(runs.map(entry => entry.work))
      await writing
    }
  }
}
