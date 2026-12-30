import type { Usage } from '@earendil-works/pi-ai'
import { childTurnLimit, type BotChannel, type BotRun, type BotSettings, type RoleProfile } from '../../../shared/bots'
import type { createSubagentRunner, SubagentResult, SubagentTask } from '../../agent/subagents'

type Details = Omit<BotRun, 'started' | 'status'>
export type ChildRunner = ReturnType<typeof createSubagentRunner>
export type StartRun = (details: Details) => ReturnType<typeof trackRun>
export type ChildUsage = { provider: string; model: string; usage: Usage }

export function trackRun(call: BotChannel, details: Details) {
  const run: BotRun = { ...details, started: Date.now(), status: 'running' }
  const publish = () => { void call({ action: 'activity', run: { ...run } }).catch(() => {}) }
  publish()
  return {
    progress(label: string) {
      run.tools = [...(run.tools ?? []), { at: Date.now(), label }]
      publish()
    },
    done(status: BotRun['status'], samples: Usage[] = [], error?: string, output?: string) {
      if (samples.length) {
        const usage = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }
        let tokens = 0
        for (const item of samples) {
          usage.input += item.input
          usage.output += item.output
          usage.cacheRead += item.cacheRead
          usage.cacheWrite += item.cacheWrite
          tokens += item.totalTokens
        }
        Object.assign(run, { tokens, usage })
      }
      Object.assign(run, { status, ended: Date.now(), error, output })
      publish()
    }
  }
}

export function childExecution(run: ChildRunner, start: StartRun, settings: BotSettings, details: Details & Partial<RoleProfile>) {
  const { model, thinkingLevel, role } = details
  const { progress, done } = start(details)
  const limits = {
    maxParallel: 1, timeoutMinutes: Number.MAX_SAFE_INTEGER, maxResultChars: Number.MAX_SAFE_INTEGER,
    maxTurns: childTurnLimit(role === 'worker' ? settings.workerMaxTurns : settings.stageMaxTurns),
    defaultThinkingLevel: thinkingLevel
  }
  return {
    progress,
    invoke(task: Omit<SubagentTask, 'model'>, signal: AbortSignal, observer?: Parameters<ChildRunner>[4]) {
      const work = run({ ...task, model }, signal, progress, limits, observer)
      // Workers settle after saving the session result, including startup failures.
      return role === 'worker' ? work : work.catch(error => {
        done('failed', [], String(error))
        throw error
      })
    },
    record(reply: SubagentResult, sink: (record: ChildUsage) => void, answeredBy?: SubagentResult['answeredBy']) {
      if (reply.usage && model) sink({ provider: answeredBy?.provider ?? model.provider,
        model: answeredBy?.model ?? model.id, usage: reply.usage })
    },
    finish(reply: SubagentResult, output?: string, error = reply.status === 'failed' ? reply.text : undefined) {
      const status = reply.status === 'completed' && error ? 'failed' : reply.status
      done(status, reply.usage ? [reply.usage] : [], error, output)
    }
  }
}
