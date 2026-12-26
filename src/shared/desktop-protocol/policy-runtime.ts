import type { ToolPermissionCategory, ToolPermissionRequest } from '../types'
import type { QuestionSettings } from '../question-settings'
import { isTaskStatus, type SessionTask } from '../types'
/** Full selected SDK branch, emitted only by the owned factory callback. */
export interface NativeTaskRuntimeSnapshot {
  runtimeId: string
  revision: number
  cwd: string
  sessionPath: string
  sessionId: string
  leafId: string | null
  tasks: SessionTask[]
}

export function parseNativeTaskRuntimeSnapshot(input: unknown): NativeTaskRuntimeSnapshot {
  const row = input as NativeTaskRuntimeSnapshot
  const text = (value: unknown): value is string => typeof value === 'string' && value.length > 0
  if (!row || typeof row !== 'object' || Array.isArray(row)
    || !text(row.runtimeId) || !text(row.cwd) || !text(row.sessionPath) || !text(row.sessionId)
    || (row.leafId !== null && !text(row.leafId)) || !Number.isSafeInteger(row.revision) || row.revision < 1
    || !Array.isArray(row.tasks)) throw new Error('Invalid native task receipt')
  const ids = new Set<string>()
  for (const task of row.tasks) {
    if (!task || typeof task !== 'object' || Array.isArray(task)
      || !(typeof task.id === 'string' ? text(task.id) : Number.isSafeInteger(task.id))
      || !text(task.title) || !isTaskStatus(task.status)
      || (task.reason !== undefined && typeof task.reason !== 'string')
      || (task.blockedBy !== undefined && (!Array.isArray(task.blockedBy) || !task.blockedBy.every(Number.isFinite)))
      || (task.activeForm !== undefined && (typeof task.activeForm !== 'string'))
      || (task.description !== undefined && (typeof task.description !== 'string'))
      || ids.has(String(task.id))) throw new Error('Invalid native task row')
    ids.add(String(task.id))
  }
  return structuredClone(row)
}

/** First-party Plan factory observation, after restore and tool application. */
export interface NativeModeRuntimeFact {
  runtimeId: string
  revision: number
  cwd: string
  sessionPath: string
  sessionId: string
  mode: 'build' | 'plan'
}

export function parseNativeModeRuntimeFact(input: unknown): NativeModeRuntimeFact {
  const row = input as NativeModeRuntimeFact
  if (!row || typeof row !== 'object' || Array.isArray(row)
    || ['runtimeId', 'cwd', 'sessionPath', 'sessionId'].some(key => typeof row[key as keyof NativeModeRuntimeFact] !== 'string' || !row[key as keyof NativeModeRuntimeFact])
    || !Number.isSafeInteger(row.revision) || row.revision < 1
    || (row.mode !== 'build' && row.mode !== 'plan')) throw new Error('Invalid native mode fact')
  return { runtimeId: row.runtimeId, revision: row.revision, cwd: row.cwd,
    sessionPath: row.sessionPath, sessionId: row.sessionId, mode: row.mode }
}

/** Private inherited runtime pipe, never renderer-authored authority. */
export interface PolicyExecutionRequest {
  toolCallId: string
  toolName: string
  cwd: string
  categories: ToolPermissionCategory[]
  permission?: Pick<ToolPermissionRequest, 'toolName' | 'category' | 'policyCategories' | 'summary' | 'detail' | 'risks' | 'canRemember' | 'subagent'>
}

export interface PermissionRuntimeChannel {
  bot?: import('../bots').BotChannel
  /** Only the SDK call ID and editor command cross FD3. The host supplies the actor. */
  creation?: {
    enabled(): Promise<boolean>
    call(toolCallId: string, command: import('../creation').CreationCommand): Promise<unknown>
  }
  beginExecution(request: PolicyExecutionRequest, signal?: AbortSignal): Promise<{ leaseId: string }>
  endExecution(leaseId: string): Promise<void>
  getQuestionSettings(): Promise<QuestionSettings>
  /** Internal runtime composition; never placed on the extension facade. */
  publishNativeTasks?(snapshot: NativeTaskRuntimeSnapshot | null): Promise<void>
  publishNativeMode?(fact: NativeModeRuntimeFact | null): Promise<void>
  retire(): void
  shutdown(): Promise<void>
}
