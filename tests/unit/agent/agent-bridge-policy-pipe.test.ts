import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { duplexPair } from 'node:stream'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import * as atomicJson from '../../../src/main/atomic-json-file'
import type { RpcClient } from '@earendil-works/pi-coding-agent'
import { connectPermissionRuntimeChannel } from '../../../src/host/policy-pipe'
import { recordPermissionIntent } from '../../../src/host/policy-client'
import { createPermissionToolWrapper } from '../../../src/main/agent/permission-runtime'
import { BotGroups } from '../../../src/main/bots/groups'
import { botSettings, type Bot } from '../../../src/shared/bots'
import { AgentBridge } from '../../../src/main/agent/agent-bridge'
import { BackendPool } from '../../../src/main/agent/backend-pool'
import type { BackendRecord } from '../../../src/main/agent/types'
import { RunStore } from '../../../src/main/run-store'
import type { PolicyExecutionRequest } from '../../../src/shared/desktop-protocol/policy-runtime'

const roots: string[] = []
afterEach(async () => { vi.restoreAllMocks(); await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true }))) })

async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-policy-gateway-'))
  roots.push(root)
  const bridge = new AgentBridge(new RunStore(join(root, 'runs.json')), undefined, undefined, undefined, undefined, {
    userDataPath: () => root, sdkAgentDirPath: () => join(root, 'agent'),
    writeClipboardText: () => {}, openExternal: async () => {}
  })
  const client = {} as RpcClient
  const backend = { key: 'gateway', cwd: root, client, activeRunId: 'run', phase: 'running', busy: true } as BackendRecord
  const internal = bridge as unknown as {
    backendPool: BackendPool
    authorizeRuntimeExecution(backend: BackendRecord, client: RpcClient, request: PolicyExecutionRequest, assertPipe: () => void, signal?: AbortSignal, groupYolo?: boolean): Promise<() => void>
    clearToolPermissionRequest(id: string): unknown
    clearSubagentPermissions(backend: BackendRecord): void
    yoloSessions: Set<string>
    toolPermissionStore: {
      load(): Promise<void>
      readSource(): Promise<unknown>
    }
  }
  internal.backendPool.add(backend)
  await bridge.getToolPermissionPolicy(root)
  const input: PolicyExecutionRequest = {
    toolCallId: 'call', toolName: 'fetch', cwd: root, categories: ['network'],
    permission: { toolName: 'fetch', category: 'network', policyCategories: ['network'],
      summary: 'fetch', detail: 'fetch', risks: [], canRemember: true }
  }
  let alive = true
  return { bridge, backend, client, internal, input, root,
    disconnect: () => { alive = false },
    authorize: () => internal.authorizeRuntimeExecution(backend, client, input, () => { if (!alive) throw new Error('pipe retired') }) }
}

it('scopes YOLO to each originating group call independently of private messages and deny', async () => {
  const h = await fixture()
  const [host, runtime] = duplexPair()
  const owner = h.bridge.attachOwnedPolicyPipe(host, { cwd: h.root, assertCurrent() {},
    authorize: (...args) => h.internal.authorizeRuntimeExecution(h.backend, h.client, ...args) })
  const client = connectPermissionRuntimeChannel(runtime, async () => {
    await Promise.resolve()
    const lease = await client.channel.beginExecution(h.input)
    await client.channel.endExecution(lease.leaseId)
    return 'ran'
  })
  await Promise.all([owner.ready, client.ready])
  const call = (enabled: boolean) => owner.runDesktop({ name: 'bot-group', argument: '', sessionId: 's',
    sessionPath: 'one', leafId: null }, undefined, () => enabled)
  try {
    h.internal.yoloSessions.add(h.backend.key)
    const waiting = call(false)
    await vi.waitFor(() => expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(1))
    h.internal.yoloSessions.clear()
    expect(await call(true)).toBe('ran')
    const [pending] = h.bridge.getPendingToolPermissionRequests()
    await h.bridge.resolveToolPermission(pending.id, 'allow-once')
    expect(await waiting).toBe('ran')
    expect(h.internal.yoloSessions.size).toBe(0)
    await h.bridge.setToolPermissionPolicy(h.root, { network: 'deny' })
    await expect(call(true)).rejects.toThrow()
  } finally {
    for (const pending of h.bridge.getPendingToolPermissionRequests()) h.internal.clearToolPermissionRequest(pending.id)
    await client.channel.shutdown()
    await owner.confirmProcessExit()
    runtime.destroy()
  }
})

it.each(['stop', 'remove'])('cancels only the waiting group approval on %s, through the runtime pipe', async action => {
  const h = await fixture()
  const [host, runtime] = duplexPair()
  const owner = h.bridge.attachOwnedPolicyPipe(host, { cwd: h.root, assertCurrent() {},
    authorize: (request, check, signal) => h.internal.authorizeRuntimeExecution(h.backend, h.client, request, check, signal) })
  const client = connectPermissionRuntimeChannel(runtime)
  await Promise.all([owner.ready, client.ready])
  const execute = vi.fn(async (_id: string, _input: unknown, _signal?: AbortSignal) => ({ content: [], details: {} }))
  const tool = createPermissionToolWrapper(client.channel, { cwd: h.root, categories: () => ['network'] })({
    name: 'fetch', label: 'fetch', description: 'fixture', parameters: { type: 'object', properties: {} }, execute
  })
  const calls: string[] = []
  const members = ['a','b'].map(botId => ({ botId, name: botId, duty: '', status: 'active' as const }))
  const rooms = new BotGroups(h.root, async id => ({ botId: id, status: 'active', settings: botSettings('direct') } as Bot),
    async (bot, _, signal) => {
      calls.push(bot.botId)
      if (bot.botId === 'a') {
        const input = {}
        Object.defineProperty(input, Symbol.for('oneiron.subagent.abort'), { value: signal })
        const toolCallId = 'subagent-group-1'
        recordPermissionIntent({ toolCallId, toolName: 'fetch', input }, { cwd: h.root }, h.input.permission)
        await tool.execute(toolCallId, input, new AbortController().signal)
      }
      return { text: bot.botId }
    })
  vi.stubEnv('ONEIRON_POLICY_OWNER_REQUIRED', '1')
  const other = h.authorize().catch(error => error)
  try {
    await vi.waitFor(() => expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(1))
    const [sibling] = h.bridge.getPendingToolPermissionRequests()
    const room = rooms.save({ id: '', name: '工作组', members, host: 'a', announcement: '', mode: 'free' }, members)
    rooms.send(room.id, '@a@b 处理')
    await vi.waitFor(() => expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(2))
    const waiting = h.bridge.getPendingToolPermissionRequests().find(r => r.subagent)!
    if (action === 'stop') rooms.stop(room.id)
    else rooms.save({ ...room, members: members.slice(1) }, members)
    await vi.waitFor(() => expect(rooms.read(room.id).runningMode).toBeUndefined())
    expect(calls).toEqual(action === 'stop' ? ['a'] : ['a','b'])
    expect(h.bridge.getPendingToolPermissionRequests()).toEqual([sibling])
    await expect(h.bridge.resolveToolPermission(waiting.id, 'allow-once')).rejects.toThrow()
    expect(execute).not.toHaveBeenCalled()
  } finally {
    vi.unstubAllEnvs()
    for (const pending of h.bridge.getPendingToolPermissionRequests()) h.internal.clearToolPermissionRequest(pending.id)
    await other
    await rooms.shutdown()
    await client.channel.shutdown()
    await owner.confirmProcessExit()
    runtime.destroy()
  }
})

it('authorizes at execution, remembers only the current client and policy epoch, and rechecks at commit', async () => {
  const h = await fixture()
  const pending = h.authorize()
  await Promise.resolve()
  const request = h.bridge.getPendingToolPermissionRequests()[0]
  expect(request.toolName).toBe('fetch')
  await h.bridge.resolveToolPermission(request.id, 'allow-session')
  const assertCurrent = await pending
  expect(() => assertCurrent()).not.toThrow()
  const remembered = await h.authorize()
  expect(() => remembered()).not.toThrow()
  await h.bridge.setToolPermissionPolicy(h.root, { network: 'deny' })
  expect(() => assertCurrent()).toThrow()
  await expect(h.authorize()).rejects.toThrow()
})

it('rejects an approval after backend retirement and treats risks as single-use', async () => {
  const h = await fixture()
  h.input.permission!.risks = ['sensitive-path']
  const pending = h.authorize()
  const observed = pending.catch(error => error)
  await Promise.resolve()
  const request = h.bridge.getPendingToolPermissionRequests()[0]
  expect(request.canRemember).toBe(false)
  await expect(h.bridge.resolveToolPermission(request.id, 'allow-session')).rejects.toThrow()
  h.internal.backendPool.delete(h.backend.key)
  await expect(h.bridge.resolveToolPermission(request.id, 'allow-once')).rejects.toThrow()
  expect(await observed).toBeInstanceOf(Error)
})

it('remembers complete category combinations without combining separate approvals', async () => {
  const h = await fixture()
  await h.bridge.setToolPermissionPolicy(h.root, { read: 'ask', network: 'ask' })
  for (const category of ['read', 'network'] as const) {
    h.input.categories = [category]
    h.input.permission!.category = category
    h.input.permission!.policyCategories = [category]
    const approval = h.authorize()
    await Promise.resolve()
    const request = h.bridge.getPendingToolPermissionRequests()[0]
    await h.bridge.resolveToolPermission(request.id, 'allow-session')
    await approval
  }
  h.input.categories = ['read', 'network']
  h.input.permission!.policyCategories = ['network', 'read']
  const combined = h.authorize()
  await Promise.resolve()
  const request = h.bridge.getPendingToolPermissionRequests()[0]
  expect(request.policyCategories).toEqual(['network', 'read'])
  await h.bridge.resolveToolPermission(request.id, 'allow-session')
  await combined
  h.input.categories.reverse()
  const lease = await h.authorize()
  expect(() => lease()).not.toThrow()
})

it('YOLO skips ordinary prompts and retains deny and epoch checks', async () => {
  const h = await fixture()
  h.internal.yoloSessions.add(h.backend.key)
  h.input.permission!.risks = ['sensitive-path']
  const lease = await h.authorize()
  expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(0)
  await h.bridge.setToolPermissionPolicy(h.root, { network: 'deny' })
  expect(() => lease()).toThrow()
  await expect(h.authorize()).rejects.toThrow()
  await h.bridge.setToolPermissionPolicy(h.root, { network: 'ask' })
  expect(() => lease()).toThrow()
  const renewed = await h.authorize()
  expect(() => renewed()).not.toThrow()
  expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(0)
})

it.each(['queued', 'staged'] as const)('rejects project approval when pipe retires while %s', async stage => {
  const h = await fixture()
  await h.bridge.setToolPermissionPolicy(h.root, { network: 'ask' })
  const before = await readFile(join(h.root, 'oneiron-tool-permissions.json'), 'utf8')
  const approval = h.authorize()
  const observed = approval.catch(error => error)
  await Promise.resolve()
  const request = h.bridge.getPendingToolPermissionRequests()[0]
  const store = h.internal.toolPermissionStore
  let reached!: () => void, resume!: () => void
  const entered = new Promise<void>(resolve => { reached = resolve })
  const gate = new Promise<void>(resolve => { resume = resolve })
  if (stage === 'queued') {
    // Hold the actual source read inside the shared policy queue.
    const original = store.readSource.bind(store)
    vi.spyOn(store, 'readSource').mockImplementation(async () => { reached(); await gate; return original() })
  } else {
    const original = atomicJson.writeAtomicJson
    vi.spyOn(atomicJson, 'writeAtomicJson').mockImplementation((path, content, beforePublish) =>
      original(path, content, () => { h.disconnect(); beforePublish?.() }))
  }
  const resolution = h.bridge.resolveToolPermission(request.id, 'allow-project')
  if (stage === 'queued') { await entered; h.disconnect(); resume() }
  await expect(resolution).rejects.toThrow()
  expect(await readFile(join(h.root, 'oneiron-tool-permissions.json'), 'utf8')).toBe(before)
  expect((await h.bridge.getToolPermissionPolicy(h.root)).rules.network).toBe('ask')
  h.internal.clearToolPermissionRequest(request.id)
  expect(await observed).toBeInstanceOf(Error)
  vi.restoreAllMocks()
})

it('retires a factory preflight before waiting for its original start', async () => {
  const h = await fixture()
  let release!: () => void, retired = false, spawned = false
  const gate = new Promise<void>(resolve => { release = resolve })
  const client = { process: null, stop: vi.fn(async () => { retired = true }) }
  const backend = { key: 'preflight', cwd: h.root, client, phase: 'starting' } as unknown as BackendRecord
  const pool = new BackendPool()
  Object.assign(h.bridge, {
    backendPool: pool,
    runtimeFactory: { didNotSpawn: (candidate: unknown) => candidate === client },
    cancelModelProviderAuth: vi.fn(), markSubagentBackendGone: vi.fn(),
    interruptBackendRuns: vi.fn(async () => {}), pushRunningSessionPaths: vi.fn(), setStatus: vi.fn(),
    pushRunCheckpoint: vi.fn(), runStore: { flush: vi.fn(async () => {}) }
  })
  const start = pool.start(backend.key, async () => {
    pool.add(backend)
    await gate
    if (retired) { pool.delete(backend.key); throw new Error('retired') }
    spawned = true
    return backend
  })
  void start.catch(() => {})
  await Promise.resolve(); await Promise.resolve()
  const stopped = h.bridge.stop()
  let done = false
  void stopped.then(() => { done = true }, () => { done = true })
  expect(client.stop).toHaveBeenCalledOnce()
  expect(retired).toBe(true)
  await Promise.resolve()
  expect(done).toBe(false)
  release()
  // stop observes the original start failure; retirement still prevents spawn.
  const failure = await stopped.catch(error => error)
  expect(failure).toBeInstanceOf(AggregateError)
  expect(failure.errors).toEqual(expect.arrayContaining([expect.objectContaining({ message: 'retired' })]))
  expect(spawned).toBe(false)
})

it('clears private subagent approvals without writing an SDK UI response', async () => {
  const h = await fixture()
  const write = vi.fn()
  Object.assign(h.client, { process: { stdin: { write } } })
  h.input.permission!.subagent = true
  const approval = h.authorize()
  const observed = approval.catch(error => error)
  await Promise.resolve()
  expect(h.bridge.getPendingToolPermissionRequests()).toHaveLength(1)
  h.internal.clearSubagentPermissions(h.backend)
  expect(write).not.toHaveBeenCalled()
  expect(await observed).toBeInstanceOf(Error)
})
