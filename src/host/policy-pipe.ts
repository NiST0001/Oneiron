import { AsyncLocalStorage } from 'node:async_hooks'
import { Socket } from 'node:net'
import { resolve } from 'node:path'
import type { Duplex } from 'node:stream'
import { TextDecoder } from 'node:util'
import type { ToolPermissionStore } from '../main/tool-permissions'
import type { GroupReporter } from '../main/bots/groups/runtime'
import { isToolPermissionCategory, type ToolPermissionCategory } from '../shared/types'
import { CREATION_TOOL_NAME, CREATION_TOOL_OPERATIONS } from '../shared/capabilities'
import type { CreationCommand } from '../shared/creation'
import { validateQuestionSettings, type QuestionSettings } from '../shared/question-settings'
import { parseDesktopDocument } from '../shared/desktop-protocol/handshake'
import {
  parseNativeTaskRuntimeSnapshot, parseNativeModeRuntimeFact, type NativeModeRuntimeFact,
  type NativeTaskRuntimeSnapshot,
  type PermissionRuntimeChannel, type PolicyExecutionRequest
} from '../shared/desktop-protocol/policy-runtime'
import { encodeFrame, FrameDecoder } from './frame-codec'

const LIMIT = 1024 * 1024
function record(value: unknown): Record<string, any> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid policy frame')
  return value as Record<string, any>
}
function exact(value: Record<string, any>, keys: string[]): void {
  if (Object.keys(value).length !== keys.length || keys.some(key => !Object.hasOwn(value, key))) throw new Error('Invalid policy schema')
}
// Only public channel diagnostics cross this pipe. Keep raw transport and host errors local.
function chatError(error: unknown, operation: string) {
  const reason = error instanceof Error ? error.message : ''
  if (/^OneBot 11 API -?\d+( NERONET_[A-Z0-9_]+)?$/.test(reason)) {
    if (reason.endsWith(' NERONET_MESSAGE_NOT_FOUND')) return '消息不存在或已失效，请核对 messageId：' + reason
    if (reason.endsWith(' NERONET_ACTION_FORBIDDEN')) return 'OneBot 服务端未开放此操作：' + reason
    return reason
  }
  if (['当前消息没有引用原消息', '当前聊天中未找到该消息', '仅支持群聊', '请指定回应表情编号', '请指定消息编号',
    '渠道消息已结束或账号已离线', '渠道消息已结束', '目标离线、已屏蔽或群设置未开放该操作',
    'messageId 填成了发言者 账号 ID；回应当前消息请省略 messageId'].includes(reason)) return reason
  if (operation === 'message') {
    if (['此群已关闭图片接收', '请重新查看合并转发并核对图片编号'].includes(reason)) return reason
    return '消息或转发图片读取失败，请检查连接或原件是否已失效'
  }
  return '表情回应操作未确认，请核对消息和连接状态'
}
function bounded(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && !value.includes('\0')
}
function transport(stream: Duplex, receive: (value: Record<string, any>) => void, broken: () => void,
  numericReply?: (id: number) => boolean) {
  const decoder = new FrameDecoder(LIMIT)
  const fragments: Uint8Array[] = []
  const utf8 = new TextDecoder('utf-8', { fatal: true })
  let failed = false
  let tail = Promise.resolve()
  const fail = () => { if (!failed) { failed = true; broken(); stream.destroy() } }
  stream.on('error', fail); stream.on('close', fail); stream.on('end', fail)
  stream.on('data', (chunk: Buffer) => {
    try {
      if (failed) throw new Error('Policy pipe closed')
      let offset = 0
      while (offset < chunk.length) {
        const part = decoder.read(chunk.subarray(offset)); offset += part.bytesRead
        if (part.frame) {
          // Writes are serialized per logical message. A leading NUL (never
          // present in JSON) marks a non-final binary fragment, including
          // splits within a UTF-8 character. Normal frames stay unchanged.
          if (part.frame[0] === 0 && part.frame.length === LIMIT) {
            fragments.push(part.frame.subarray(1))
            continue
          }
          const body = fragments.length ? Buffer.concat([...fragments, part.frame]) : part.frame
          fragments.length = 0
          const parsed = parseDesktopDocument(utf8.decode(body), value => {
            const envelope = record(value)
            if (envelope.kind === 'request' && envelope.method === 'creation.request') {
              return { number: (path, n) => path[0] === 'params' && path[1] === 'args' ? Number.isFinite(n) : undefined }
            }
            // Model output belongs to the operation. Keep request IDs, sources and revisions canonical.
            if (envelope.kind === 'request' && envelope.method === 'bot.request') {
              const action = envelope.params?.action
              const field = action === 'people' ? 'update' : action === 'commit' ? 'changes' : action === 'learn' ? 'insights' : undefined
              if (field) return { number: (path, n) => {
                if (path[0] !== 'params') return
                if (path[1] === field) return Number.isFinite(n)
                // Reflection sends stored evidence back verbatim, including older signed scores.
                if (action === 'learn' && path[1] === 'facts' && path[2] === '[]' && path.length === 4
                  && (path[3] === 'weight' || path[3] === 'confidence')) return Number.isFinite(n)
              } }
            }
            if (envelope.kind === 'response' && numericReply?.(envelope.id)) {
              return { number: (path, n) => path[0] === 'value' ? Number.isFinite(n) : undefined }
            }
          })
          if (!parsed.ok) throw new Error('Invalid policy JSON')
          receive(record(parsed.value))
        }
      }
    } catch { fail() }
  })
  return {
    fail,
    write(value: unknown): Promise<void> {
      if (failed) return Promise.reject(new Error('Policy pipe closed'))
      let body: Buffer
      try { body = Buffer.from(JSON.stringify(value)) }
      catch (error) { return Promise.reject(error) }
      const writeFrame = (payload: Uint8Array) => new Promise<void>((done, reject) => {
        if (failed) { reject(new Error('Policy pipe closed')); return }
        stream.write(encodeFrame(payload, LIMIT), error => {
          if (error || failed) { reject(error ?? new Error('Policy pipe closed')); return }
          done()
        })
      })
      tail = tail.then(async () => {
        let offset = 0
        while (body.length - offset > LIMIT) {
          const fragment = Buffer.allocUnsafe(LIMIT)
          fragment[0] = 0
          offset += body.copy(fragment, 1, offset, offset + LIMIT - 1)
          await writeFrame(fragment)
        }
        await writeFrame(body.subarray(offset))
      })
      void tail.catch(fail)
      return tail
    },
    drain: () => tail
  }
}

export interface DesktopRuntimeRequest {
  name: import('../shared/slash-commands').PiRuntimeCommand | 'session-leaf'
    | 'fork-points' | 'rewind-entry' | 'rewind-mode' | 'task-edit' | 'bot-compact' | 'bot-reflect' | 'bot-wakeup' | 'bot-wakeup-stop' | 'bot-group' | 'bot-group-stop'
  task?: import('../shared/desktop-protocol/native-p4-tasks').TaskEdit
  argument: string
  sessionId: string
  sessionPath: string
  leafId: string | null
}
type DesktopHandler = (request: DesktopRuntimeRequest, progress?: GroupReporter) => Promise<string>

/** Authority is the actual fourth inherited pipe and its captured backend, not a JSON nonce. */
export function attachPolicyOwnerPipe(stream: Duplex, options: {
  cwd: string; store: ToolPermissionStore; assertCurrent(): void; questions(): Promise<QuestionSettings>
  bot?: import('../shared/bots').BotChannel
  creation?: { enabled(): boolean; call(command: CreationCommand): Promise<unknown> }
  authorize?(request: PolicyExecutionRequest, assertPipe: () => void, signal?: AbortSignal, groupYolo?: boolean): Promise<() => void>
  onRetire?(): void
}) {
  let retired = false, exited = false, hello = false, lastId = 0
  let processClose: Promise<void> | undefined
  let nativeMode: NativeModeRuntimeFact | undefined
  let nativeTasks: NativeTaskRuntimeSnapshot | undefined
  let nativeTaskRuntime: string | undefined
  let nativeTaskRevision = 0
  // Reverse requests have their own IDs, separate from runtime permission calls.
  let desktopId = 0
  const desktop = new Map<number, { resolve(text: string): void; reject(error: Error): void; progress?: GroupReporter; groupYolo?: () => boolean }>()
  const outreach = new Map<number, AbortController>()
  const retire = () => {
    if (retired) return
    retired = true
    for (const controller of outreach.values()) controller.abort()
    for (const flight of desktop.values()) flight.reject(new Error('Desktop runtime retired'))
    desktop.clear()
    nativeTasks = undefined
    nativeMode = undefined
    options.onRetire?.()
  }
  // A disconnected partial transaction stays held until verified process exit.
  const leases = new Map<string, { release(): void; creationCall?: string }>()
  const approvals = new Map<number, AbortController>()
  const pending = new Set<Promise<unknown>>()
  let readyResolve!: () => void, readyReject!: (error: Error) => void
  const ready = new Promise<void>((yes, no) => { readyResolve = yes; readyReject = no })
  void ready.catch(() => {})
  const assertCurrent = () => {
    if (retired || exited) throw new Error('Policy owner retired')
    options.assertCurrent()
  }
  const io = transport(stream, message => {
    if (!hello) {
      exact(message, ['kind', 'version'])
      if (message.kind !== 'policy-hello' || message.version !== 1) throw new Error('Policy version')
      assertCurrent(); hello = true
      void io.write({ kind: 'policy-ready', version: 1 }).then(readyResolve, readyReject)
      return
    }
    if (message.kind === 'cancel-approval' || message.kind === 'cancel-outreach') {
      exact(message, ['kind', 'id'])
      const requests = message.kind === 'cancel-outreach' ? outreach : approvals
      requests.get(message.id)?.abort()
      return
    }
    if (message.kind === 'desktop-progress') {
      // Only the matching final result settles this desktop call.
      try { desktop.get(message.id)?.progress?.(message.event) } catch { /* Display only. */ }
      return
    }
    if (message.kind === 'desktop-result') {
      const flight = desktop.get(message.id)
      if (!flight) return
      desktop.delete(message.id)
      if (typeof message.text === 'string') flight.resolve(message.text)
      else flight.reject(new Error('Desktop command failed'))
      return
    }
    exact(message, ['kind', 'id', 'method', 'params'])
    if (message.kind !== 'request' || !Number.isSafeInteger(message.id) || message.id <= lastId) throw new Error('Policy identity')
    lastId = message.id
    // Register before yielding: begin and cancel can arrive in a single read.
    const approval = message.method === 'execution.begin' && message.params?.permission?.subagent === true
      ? new AbortController() : undefined
    if (approval) approvals.set(message.id, approval)
    const contact = message.method === 'bot.request' && (message.params?.action === 'channelConnection' || message.params?.action === 'outreach' || message.params?.action === 'replyImage' || message.params?.action === 'channelManage' || message.params?.action === 'channelChat'
      || (message.params?.action === 'group' && message.params.request?.images?.length))
      ? new AbortController() : undefined
    if (contact) outreach.set(message.id, contact)
    const operation = Promise.resolve().then(async () => {
      if (message.method === 'execution.end') {
        const p = record(message.params); exact(p, ['leaseId'])
        if (!bounded(p.leaseId) || !leases.has(p.leaseId)) throw new Error('Unknown execution receipt')
        leases.get(p.leaseId)!.release(); leases.delete(p.leaseId)
        return null
      }
      assertCurrent()
      // JSON omits undefined, but every successful reply must carry a value.
      if (message.method === 'bot.request' && options.bot) {
        contact?.signal.throwIfAborted()
        return (await (contact ? options.bot(message.params, contact.signal) : options.bot(message.params))) ?? null
      }
      if (message.method === 'creation.enabled') return options.creation?.enabled() ?? false
      if (message.method === 'creation.request') {
        const p = record(message.params); exact(p, ['toolCallId', 'op', 'args'])
        const args = record(p.args)
        if (!options.creation?.enabled() || nativeMode?.mode === 'plan' || !CREATION_TOOL_OPERATIONS.includes(p.op)
          || ['source', 'actor', 'cwd', 'sessionPath', 'sessionId', 'botId'].some(key => Object.hasOwn(args, key))) {
          throw new Error('Creation operation unavailable')
        }
        // Only an admitted SDK execute on this pipe may consume its own call.
        const lease = [...leases.values()].find(entry => entry.creationCall === p.toolCallId)
        if (!lease?.creationCall) throw new Error('Creation execution unavailable')
        delete lease.creationCall
        const result = await options.creation.call({ op: p.op, args })
        assertCurrent()
        return result
      }
      if (message.method === 'nativeMode.publish') {
        if (message.params === null) { nativeMode = undefined; return null }
        const fact = parseNativeModeRuntimeFact(message.params)
        if (resolve(fact.cwd) !== resolve(options.cwd)
          || (nativeMode && (nativeMode.runtimeId !== fact.runtimeId || fact.revision <= nativeMode.revision))) throw new Error('Native mode source retired')
        nativeMode = fact
        return null
      }
      if (message.method === 'nativeTasks.publish') {
        // This captured connection is the software owner boundary. Runtime IDs
        // correlate replacement; peer strings alone never select another pipe.
        if (message.params === null) {
          nativeTasks = undefined; nativeTaskRuntime = undefined; nativeTaskRevision = 0
          return null
        }
        const snapshot = parseNativeTaskRuntimeSnapshot(message.params)
        if (resolve(snapshot.cwd) !== resolve(options.cwd)
          || (nativeTaskRuntime !== undefined && snapshot.runtimeId !== nativeTaskRuntime)
          || snapshot.revision <= nativeTaskRevision) throw new Error('Native task source retired')
        nativeTaskRuntime = snapshot.runtimeId; nativeTaskRevision = snapshot.revision
        nativeTasks = snapshot
        return null
      }
      if (message.method === 'questions.get') {
        if (message.params !== null) throw new Error('Invalid question read')
        const settings = validateQuestionSettings(await options.questions())
        assertCurrent(); return settings
      }
      if (message.method !== 'execution.begin') throw new Error('Unknown policy operation')
      const p = record(message.params)
      const groupCall = p.groupCall
      exact(p, ['toolCallId', 'toolName', 'cwd', 'categories', ...(Object.hasOwn(p, 'permission') ? ['permission'] : []),
        ...(groupCall !== undefined ? ['groupCall'] : [])])
      // The runtime can identify its originating call; only the owner holds the room switch.
      const groupYolo = groupCall === undefined ? undefined : desktop.get(groupCall)?.groupYolo
      if (groupCall !== undefined && !groupYolo) throw new Error('Group call retired')
      if (!bounded(p.toolCallId) || !bounded(p.toolName) || !bounded(p.cwd) || resolve(p.cwd) !== resolve(options.cwd)
        || !Array.isArray(p.categories) || new Set(p.categories).size !== p.categories.length
        || p.categories.some((category: unknown) => !isToolPermissionCategory(category))) throw new Error('Invalid execution scope')
      if (p.permission !== undefined) {
        const meta = record(p.permission)
        exact(meta, ['toolName', 'category', 'policyCategories', 'summary', 'detail', 'risks', 'canRemember', ...(Object.hasOwn(meta, 'subagent') ? ['subagent'] : [])])
        if (meta.toolName !== p.toolName || !isToolPermissionCategory(meta.category) || !Array.isArray(meta.policyCategories)
          || meta.policyCategories.length !== p.categories.length || meta.policyCategories.some((category: unknown) => !p.categories.includes(category))
          || !bounded(meta.summary) || !bounded(meta.detail)
          || typeof meta.canRemember !== 'boolean' || (meta.subagent !== undefined && typeof meta.subagent !== 'boolean')
          || !Array.isArray(meta.risks) || meta.risks.some((risk: unknown) => !['outside-workspace', 'sensitive-path', 'destructive-command'].includes(risk as string))) throw new Error('Invalid permission receipt')
      }
      if (p.toolName === CREATION_TOOL_NAME && (!options.creation?.enabled() || nativeMode?.mode === 'plan')) {
        throw new Error('Creation tool unavailable')
      }
      if (!options.authorize) throw new Error('Policy authorization port unavailable')
      const authorization = await options.authorize(p as unknown as PolicyExecutionRequest, assertCurrent, approval?.signal, groupYolo?.())
      const lease = await options.store.beginExecution(options.cwd, p.categories as ToolPermissionCategory[], () => { assertCurrent(); authorization() })
      // Never release a possibly delivered admission on disconnect. Actual SDK
      // execute end, or its verified process exit, owns release.
      leases.set(lease.leaseId, p.toolName === CREATION_TOOL_NAME ? { ...lease, creationCall: p.toolCallId } : lease)
      return { leaseId: lease.leaseId }
    }).finally(() => {
      if (approval) approvals.delete(message.id)
      if (contact) outreach.delete(message.id)
    })
    // Keep the slot through the actual response write callback, including failure.
    // Waiting on the already-settled operation here would spin while a write stalls.
    const response = operation.then(
      value => io.write({ kind: 'response', id: message.id, ok: true, value }),
      error => {
        const op = message.method === 'bot.request' && message.params?.action === 'channelChat' && message.params.request?.operation
        return io.write({ kind: 'response', id: message.id, ok: false, ...(['react', 'reactions', 'message'].includes(op) && { reason: chatError(error, op) }) })
      }
    ).catch(() => {})
    pending.add(response)
    void response.then(() => pending.delete(response))
  }, () => { retire(); readyReject(new Error('Policy pipe disconnected')) })
  return {
    ready,
    retire,
    async runDesktop(request: DesktopRuntimeRequest, progress?: GroupReporter, groupYolo?: () => boolean): Promise<string> {
      assertCurrent()
      const id = ++desktopId
      const result = new Promise<string>((resolve, reject) => desktop.set(id, { resolve, reject, progress, groupYolo: request.name === 'bot-group' ? groupYolo ?? (() => false) : undefined }))
      void io.write({ kind: 'desktop', id, request, ...(progress && { progress: true }) }).catch(error => {
        desktop.get(id)?.reject(error)
        desktop.delete(id)
      })
      return result
    },
    readNativeMode(): NativeModeRuntimeFact | undefined {
      try { assertCurrent() } catch { return undefined }
      return nativeMode ? { ...nativeMode } : undefined
    },
    readNativeTasks(): NativeTaskRuntimeSnapshot | undefined {
      try { assertCurrent() } catch { return undefined }
      return nativeTasks ? structuredClone(nativeTasks) : undefined
    },
    /** Call only with captured child exit and all inherited stdio closed. */
    confirmProcessExit(): Promise<void> {
      return processClose ??= Promise.resolve().then(async () => {
        retire(); exited = true
        while (pending.size) await Promise.allSettled([...pending])
        for (const lease of leases.values()) lease.release()
        leases.clear()
        stream.destroy()
      })
    }
  }
}

export function connectPermissionRuntimeChannel(stream: Duplex, runDesktop?: DesktopHandler): { channel: PermissionRuntimeChannel; ready: Promise<void> } {
  let retired = false, id = 0, connected = false
  const groupCall = new AsyncLocalStorage<number>()
  const desktopWork = new Set<Promise<void>>()
  const pending = new Map<number, { method: string; resolve(value: any): void; reject(error: Error): void }>()
  let yes!: () => void, no!: (error: Error) => void
  const ready = new Promise<void>((resolveReady, rejectReady) => { yes = resolveReady; no = rejectReady })
  void ready.catch(() => {})
  const io = transport(stream, message => {
    if (!connected) {
      exact(message, ['kind', 'version'])
      if (message.kind !== 'policy-ready' || message.version !== 1) throw new Error('Policy version')
      connected = true; yes(); return
    }
    if (message.kind === 'desktop' && runDesktop) {
      const reply = { kind: 'desktop-result', id: message.id }
      if (retired) return
      const invoke = () => message.progress ? runDesktop(message.request, event => {
        void io.write({ kind: 'desktop-progress', id: message.id, event }).catch(io.fail)
      }) : runDesktop(message.request)
      const run = message.request.name === 'bot-group' ? groupCall.run(message.id, invoke) : invoke()
      const work = run.then(text => io.write({ ...reply, text }), () => io.write(reply)).catch(() => {})
      desktopWork.add(work)
      void work.then(() => desktopWork.delete(work))
      return
    }
    if (message.ok === true) exact(message, ['kind', 'id', 'ok', 'value'])
    else exact(message, bounded(message.reason) ? ['kind', 'id', 'ok', 'reason'] : ['kind', 'id', 'ok'])
    if (message.kind !== 'response' || typeof message.ok !== 'boolean' || !Number.isSafeInteger(message.id)) throw new Error('Policy reply')
    const request = pending.get(message.id)
    if (!request) throw new Error('Unknown policy reply')
    pending.delete(message.id)
    if (message.ok) request.resolve(message.value)
    else request.reject(new Error(message.reason ?? 'Policy owner denied operation'))
  }, () => {
    retired = true; const error = new Error('Policy pipe disconnected')
    no(error)
    for (const request of pending.values()) request.reject(error)
    pending.clear()
  }, id => {
    // Bot recall distances and SDK usage costs can be fractional.
    const method = pending.get(id)?.method
    return method === 'creation.request' || method === 'bot.request'
  })
  void io.write({ kind: 'policy-hello', version: 1 }).catch(no)
  const request = async (method: string, params: unknown, ending = false, signal?: AbortSignal): Promise<any> => {
    await ready
    signal?.throwIfAborted()
    if ((retired && !ending) || id === Number.MAX_SAFE_INTEGER) throw new Error('Policy channel unavailable')
    const requestId = ++id
    const result = new Promise<any>((resolveRequest, rejectRequest) => pending.set(requestId, { method, resolve: resolveRequest, reject: rejectRequest }))
    void io.write({ kind: 'request', id: requestId, method, params }).catch(error => {
      pending.get(requestId)?.reject(error); pending.delete(requestId)
    })
    if (!signal) return result
    // Cancellation is advisory. Only the original reply settles the request.
    const kind = method === 'bot.request' ? 'cancel-outreach' : 'cancel-approval'
    const cancel = () => { void io.write({ kind, id: requestId }).catch(io.fail) }
    signal.addEventListener('abort', cancel, { once: true })
    try { return await result } finally { signal.removeEventListener('abort', cancel) }
  }
  return { ready, channel: {
    async beginExecution(input, signal) {
      const call = groupCall.getStore()
      const reply = await request('execution.begin', call === undefined ? input : { ...input, groupCall: call }, false, signal)
      try {
        const value = record(reply); exact(value, ['leaseId'])
        if (!bounded(value.leaseId)) throw new Error('Invalid execution admission')
        return { leaseId: value.leaseId }
      } catch (error) { io.fail(); throw error }
    },
    async endExecution(leaseId) {
      const reply = await request('execution.end', { leaseId }, true)
      if (reply !== null) { io.fail(); throw new Error('Invalid execution completion') }
    },
    async getQuestionSettings() {
      const reply = await request('questions.get', null)
      try { return validateQuestionSettings(reply) } catch (error) { io.fail(); throw error }
    },
    bot: (operation, signal) => request('bot.request', operation, false, signal),
    creation: {
      enabled: () => request('creation.enabled', null),
      call: (toolCallId, { op, args }) => request('creation.request', { toolCallId, op, args })
    },
    async publishNativeMode(fact) {
      const reply = await request('nativeMode.publish', fact)
      if (reply !== null) throw new Error('Invalid native mode acknowledgement')
    },
    async publishNativeTasks(snapshot) {
      const reply = await request('nativeTasks.publish', snapshot)
      if (reply !== null) throw new Error('Invalid native task acknowledgement')
    },
    retire() { retired = true },
    async shutdown() { retired = true; await Promise.allSettled(desktopWork); await io.drain(); stream.end() }
  } }
}

export async function openPermissionRuntimeChannel(runDesktop?: DesktopHandler) {
  const connection = connectPermissionRuntimeChannel(new Socket({ fd: 3, readable: true, writable: true }), runDesktop)
  await connection.ready
  return connection.channel
}
