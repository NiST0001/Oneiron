import { ONEIRON_TOOLS } from '../../shared/capabilities'
import { mediaExtension } from '../multimodal/runtime'
import { basename, dirname, relative, resolve } from 'node:path'
import { readFile } from 'node:fs/promises'
import { nativeTaskExtensionSource } from './task-planning'
import { createNativePlanModeFactory } from './plan-mode'
import { createNativeTaskReceipts } from './native-task-receipts'
import { randomUUID } from 'node:crypto'
import {
  createAgentSessionFromServices, createAgentSessionRuntime, createAgentSessionServices,
  getAgentDir, resolveModelScopeWithDiagnostics, SessionManager, SettingsManager,
  type CreateAgentSessionRuntimeFactory, type AgentSession, type ModelRuntime
} from '@earendil-works/pi-coding-agent'
import { createAskUserTool } from './ask-user'
import { installPermissionExecutionBoundary } from './permission-runtime'
import { runDesktopCommand } from './desktop-commands'
import { openPermissionRuntimeChannel } from '../../host/policy-pipe'
import type { PermissionRuntimeChannel } from '../../shared/desktop-protocol/policy-runtime'
import { createConversationTiming } from './conversation-timing'
import { autoNameSession } from './session-auto-name'
import { botSessionSettings } from '../bots/perception/context'
import { createBotRuntime, readBotProfile } from '../bots/runtime'
import type { GroupCommand } from '../bots/groups/runtime'
import { createMessageIdentities } from './message-identities'
import { createOneironNativeExtensions, createOneironNativeLoadoutBoundary, createOneironNativeMcpCloseBarrier } from './native-extensions'
import { readCapabilityPreferences } from '../capability-settings'
import { readCapabilityResources } from '../capability-catalogue'
import { applyCapabilityMcpRegistrations, capabilityMcpRegistrationItems, loadCapabilityMcpConfiguration } from './capability-mcp'
import { capabilityResourceSettings, createCapabilityPolicy, immutableCapabilityPreferences } from './capability-policy'
import { createMcpStatusObserver } from './mcp-status-observer'
import { createSubagentControl, createSubagentRunner } from './subagents'
import { createSubagentSessionPublisher, type SubagentSessionPublisher } from './subagent-session-observer'

/** Private host arguments, not a replacement for the public pi CLI. */
export function parseRuntimeArgs(args: string[], cwd: string) {
  const extensions: string[] = []
  let sessionPath: string | undefined
  let approved = false
  let autoName = false, noExtensions = false, noSkills = false
  let tools: string[] | undefined
  for (let index = 0; index < args.length; index++) {
    const arg = args[index]
    if (arg === '--approve' || arg === '--no-approve') { approved = arg === '--approve'; continue }
    if (arg === '--auto-name') { autoName = true; continue }
    if (arg === '--no-extensions') { noExtensions = true; continue }
    if (arg === '--no-skills') { noSkills = true; continue }
    if (arg !== '--mode' && arg !== '--extension' && arg !== '--session' && arg !== '--tools') throw new Error(`Unsupported Oneiron runtime argument: ${arg}`)
    const value = args[++index]
    if (!value || value.startsWith('--')) throw new Error(`Missing value for ${arg}`)
    if (arg === '--mode' && value !== 'rpc') throw new Error('Oneiron runtime only supports RPC')
    if (arg === '--extension') extensions.push(resolve(cwd, value))
    if (arg === '--session') sessionPath = resolve(cwd, value)
    if (arg === '--tools') {
      tools = value.split(',')
      if (!tools.length || new Set(tools).size !== tools.length || tools.some(name => !['read', 'grep', 'find', 'ls', 'write', 'edit', 'bash', 'powershell'].includes(name))) throw new Error('Invalid isolated tool set')
    }
  }
  if (tools && (!noExtensions || !noSkills)) throw new Error('Explicit worker tools require isolated resources')
  return { extensions, sessionPath, approved, autoName, ...(noExtensions ? { noExtensions } : {}), ...(noSkills ? { noSkills } : {}), ...(tools ? { tools } : {}) }
}

export async function createOneironRuntime(args: string[], initialCwd = process.cwd(), dependencies: { modelRuntime?: ModelRuntime } = {}) {
  const root = resolve(initialCwd)
  const options = parseRuntimeArgs(args, root)
  let compactBot: (() => Promise<string>) | undefined
  let groupBot: GroupCommand | undefined
  let wakeBot: ((id: string, stop?: boolean) => Promise<string>) | undefined
  let reflectBot: (() => Promise<string>) | undefined
  let desktopRuntime: Awaited<ReturnType<typeof createAgentSessionRuntime>> | undefined
  const policy: PermissionRuntimeChannel | undefined =
    process.env.ONEIRON_POLICY_OWNER_REQUIRED === '1' ? await openPermissionRuntimeChannel((request, progress) =>
      runDesktopCommand(desktopRuntime?.session, request, previousTasks?.edit, compactBot, reflectBot, wakeBot, groupBot, progress)) : undefined
  let policyEpoch: object = {}
  // Select only the exact application-produced module bytes; no user data is
  // evaluated or used as a factory. The compiled inline implementation owns it.
  const taskPaths = new Set<string>()
  if (policy?.publishNativeTasks) {
    for (const path of options.extensions) {
      if (basename(path) === 'oneiron-native-task-extension.ts' && await readFile(path, 'utf8') === nativeTaskExtensionSource()) taskPaths.add(path)
    }
  }
  // Composition metadata selects a generated CLI instance in this invocation.
  // Workers may inherit the metadata while explicitly loading no Plan entry.
  const ownedPlanPath = policy?.publishNativeMode && process.env.ONEIRON_OWNED_PLAN_MODE_EXTENSION
    ? resolve(root, process.env.ONEIRON_OWNED_PLAN_MODE_EXTENSION) : undefined
  const planPath = options.extensions.find(path => path === ownedPlanPath)
  let previousTasks: ReturnType<typeof createNativeTaskReceipts> | undefined
  const agentDir = getAgentDir()
  const sessionManager = options.sessionPath ? SessionManager.open(options.sessionPath) : SessionManager.create(root)
  const botChannel = process.env.ONEIRON_BOT_SESSION === '1' ? policy?.bot : undefined
  if (relative(root, resolve(sessionManager.getCwd())) !== '') throw new Error('会话目录与当前项目不匹配')
  let previousSubagentPublisher: SubagentSessionPublisher | undefined
  let previousNativeClose: ReturnType<typeof createOneironNativeMcpCloseBarrier> | undefined
  let previousCapabilityPolicy: ReturnType<typeof createCapabilityPolicy> | undefined
  let previousSpeech: ReturnType<typeof import('../speech/tool').createSpeechRuntime> | undefined
  const createRuntime: CreateAgentSessionRuntimeFactory = async ({ cwd, agentDir, sessionManager, sessionStartEvent }) => {
    // Each backend belongs to one project. Cross-project switches must go
    // through AgentBridge, which checks the target project's trust first.
    if (relative(root, resolve(cwd)) !== '' || relative(root, resolve(sessionManager.getCwd())) !== '') throw new Error('跨项目会话切换必须由 Oneiron 工作台发起')
    const epoch = policyEpoch = {}
    const assertPolicyEpoch = () => { if (policyEpoch !== epoch) throw new Error('Permission runtime retired') }
    previousTasks?.retire()
    await previousSpeech?.shutdown()
    previousSpeech = undefined
    await policy?.publishNativeTasks?.(null)
    await policy?.publishNativeMode?.(null)
    let pauseWork: (() => (() => void) | undefined) | undefined
    const scopedPolicy: PermissionRuntimeChannel | undefined = policy ? {
      async beginExecution(request, signal) {
        assertPolicyEpoch()
        const resume = pauseWork?.()
        let lease
        try { lease = await policy.beginExecution(request, signal) }
        finally { resume?.() }
        try { assertPolicyEpoch(); return lease } catch (error) { await policy.endExecution(lease.leaseId); throw error }
      },
      endExecution: id => policy.endExecution(id),
      async getQuestionSettings() { assertPolicyEpoch(); const value = await policy.getQuestionSettings(); assertPolicyEpoch(); return value },
      retire: () => {}, shutdown: async () => {}
    } : undefined
    previousSubagentPublisher?.halt()
    previousCapabilityPolicy?.retire()
    // SDK swallows lifecycle-handler errors. Check the previous native MCP's
    // original close Promise BEFORE creating resource/model services for a replacement.
    await previousNativeClose?.assertClosed()
    const speech = process.env.ONEIRON_SPEECH_SETTINGS_FILE
    const capabilityFile = process.env.ONEIRON_CAPABILITY_SETTINGS_FILE
    const profile = botChannel && options.sessionPath ? await readBotProfile(botChannel) : undefined
    const preferences = immutableCapabilityPreferences(await readCapabilityPreferences(capabilityFile), profile?.settings.disabledCapabilities)
    const resources = !options.noExtensions && capabilityFile !== undefined ? await readCapabilityResources({
      cwd, agentDir, projectTrusted: options.approved, preferences
    }) : undefined
    let parent: AgentSession
    let models: ModelRuntime
    let capabilityPolicy: ReturnType<typeof createCapabilityPolicy> | undefined
    const runtimeId = randomUUID()
    let modeRevision = 0
    const planFactory = planPath ? createNativePlanModeFactory(async (mode, actualManager) => {
      if (policyEpoch !== epoch || !parent || actualManager !== parent.sessionManager) return
      if (mode === null) { await policy!.publishNativeMode!(null); return }
      const manager = parent.sessionManager
      const sessionPath = manager.getSessionFile()
      if (!sessionPath) return
      await policy!.publishNativeMode!({ runtimeId, revision: ++modeRevision, cwd: manager.getCwd(),
        sessionPath, sessionId: manager.getSessionId(), mode })
    }) : undefined
    const nativeTasks = taskPaths.size && policy ? createNativeTaskReceipts({ runtimeId, channel: policy,
      isCurrent: () => policyEpoch === epoch }) : undefined
    previousTasks = nativeTasks
    const identities = createMessageIdentities(runtimeId)
    const timing = createConversationTiming(runtimeId)
    // SDK replacement fences every old display callback before creating the
    // next runtime. Capture the real RPC command context only at tool execute.
    const subagentPublisher = createSubagentSessionPublisher({
      nonce: process.env.ONEIRON_SUBAGENT_VIEW_NONCE,
      createContext: () => parent?.extensionRunner?.createCommandContext()
    })
    previousSubagentPublisher = subagentPublisher
    const settingsManager = SettingsManager.create(cwd, agentDir, { projectTrusted: options.approved })
    let boundary: ReturnType<typeof installPermissionExecutionBoundary> | undefined
    const runChild = createSubagentRunner(() => parent, () => models, cwd, agentDir, settingsManager, () => boundary)
    const extensions = resources?.extensionPaths ?? []
    const bot = botChannel && options.sessionPath
      ? await createBotRuntime(botChannel, options.sessionPath, () => parent, () => models, runChild,
        agentDir, extensions, name => capabilityPolicy?.isToolEnabled(name) ?? true, profile) : undefined
    pauseWork = bot?.pauseWork
    const subagents = createSubagentControl(runChild, undefined, subagentPublisher,
      // Read only this existing runtime's snapshot. No refresh, login or auth lookup.
      () => models.getAvailableSnapshot().map(({ provider, id }) => ({ provider, id })),
      () => capabilityPolicy?.isToolEnabled(ONEIRON_TOOLS.subagents) ?? true, () => capabilityPolicy?.refreshNotice())
    // Capture raw and resolved tools together: ResourceLoader.reload may reread
    // settings, but cannot enlarge this runtime's already captured SDK ceiling.
    const rawDefaultTools = settingsManager.getSettings().defaultTools?.slice()
    const defaultTools = options.tools ?? (resources ? settingsManager.getDefaultTools()?.slice() : undefined)
    const loadout = createOneironNativeLoadoutBoundary(options.tools ?? rawDefaultTools)
    const mcpStatus = createMcpStatusObserver({
      createContext: () => parent?.extensionRunner?.createCommandContext() })
    const nativeClose = createOneironNativeMcpCloseBarrier()
    previousNativeClose = nativeClose
    const mcp = resources ? loadCapabilityMcpConfiguration({ cwd, agentDir, projectTrusted: options.approved, preferences }) : undefined
    capabilityPolicy = resources ? createCapabilityPolicy({ preferences, cwd, runtimeId, loadout,
      defaultTools: rawDefaultTools, items: resources.items,
      notices: [...new Set([...resources.notices, ...mcp!.notices])],
      getSessionPath: () => sessionManager.getSessionFile(), getSubagentsEnabled: subagents.isEnabled,
      getMcpItems: (pi) => [...mcp!.items, ...capabilityMcpRegistrationItems(pi.getMcpServers(), preferences, cwd)]
    }) : undefined
    previousCapabilityPolicy = capabilityPolicy
    const services = await createAgentSessionServices({
      cwd, agentDir, settingsManager: resources ? capabilityResourceSettings(settingsManager) : settingsManager,
      ...(dependencies.modelRuntime ? { modelRuntime: dependencies.modelRuntime } : {}),
      modelRuntimeSignal: AbortSignal.timeout(15_000),
      resourceLoaderOptions: {
        ...(options.noExtensions ? { noExtensions: true } : {}),
        ...(options.noSkills ? { noSkills: true, noPromptTemplates: true, noThemes: true } : {}),
        ...(resources ? { noExtensions: true, noSkills: true, noPromptTemplates: true, noThemes: true,
          additionalSkillPaths: resources.skillPaths, additionalPromptTemplatePaths: resources.promptPaths,
          additionalThemePaths: resources.themePaths, extensionsOverride: capabilityPolicy!.extensionsOverride,
          skillsOverride: capabilityPolicy!.skillsOverride } : {}),
        // Filter resource entry points before their factories run. Mandatory host
        // safety/history extensions remain loaded even when their tool is off.
        additionalExtensionPaths: [...options.extensions.filter(path => !taskPaths.has(path) && path !== planPath), ...(bot ? extensions.filter(path => path.startsWith('builtin:')) : extensions)],
        extensionFactories: [...(options.noExtensions ? [] : createOneironNativeExtensions(mcpStatus, mcp ? {
          loadConfig: () => mcp.config,
          registrations: (entries) => applyCapabilityMcpRegistrations(entries, preferences, cwd), closeBarrier: nativeClose
        } : undefined)), ...(!capabilityPolicy ? [loadout.capture] : []),
          ...(options.noExtensions ? [] : [{ name: 'oneiron-subagents', factory: subagents.extension }]),
          ...(!capabilityPolicy ? [loadout.declarations] : []), mcpStatus.extension,
          ...(planFactory ? [{ name: 'oneiron-owned-plan-mode', factory: planFactory }] : []),
          ...(capabilityPolicy ? [capabilityPolicy.extension] : []), { name: 'oneiron-message-identities', factory: identities.extension },
          { name: 'oneiron-conversation-timing', factory: timing.extension },
          ...(speech && policy ? [{ name: 'oneiron-media-input', factory: mediaExtension(dirname(speech), bot?.perceptionMedia) }] : []),
          ...(bot ? [{ name: 'oneiron-bot', factory: bot.extension }] : []),
          ...(options.autoName && !options.sessionPath && !options.noExtensions
            ? [{ name: 'oneiron-session-auto-name', factory: autoNameSession }] : []),
          ...(nativeTasks ? [{ name: 'oneiron-owned-task-planning', factory: nativeTasks.extension }] : [])]
      }
    })
    // The permanent Bot window is independent of the user's SDK compaction preference.
    services.settingsManager = bot ? botSessionSettings(settingsManager) : settingsManager
    const patterns = settingsManager.getEnabledModels()
    const scope = patterns?.length
      ? await resolveModelScopeWithDiagnostics(patterns, services.modelRuntime, { signal: AbortSignal.timeout(15_000) })
      : { scopedModels: [], diagnostics: [] }
    // Match CLI defaults for a new session, while allowing persisted sessions
    // to restore their own model and thinking level.
    const fresh = sessionManager.buildSessionContext().messages.length === 0
    const preferred = scope.scopedModels.find(({ model }) => model.provider === settingsManager.getDefaultProvider() && model.id === settingsManager.getDefaultModel())
    const selected = bot ? await bot.selection(services.modelRuntime) : fresh ? preferred ?? scope.scopedModels[0] : undefined
    const customTools: import('@earendil-works/pi-coding-agent').ToolDefinition[] = options.noExtensions ? [] : [createAskUserTool(scopedPolicy ? () => scopedPolicy.getQuestionSettings() : undefined, pauseWork), subagents.tool]
    if (bot) customTools.push(...bot.tools)
    if (speech && scopedPolicy && !options.noExtensions) {
      const { createSpeechRuntime } = await import('../speech/tool')
      previousSpeech = createSpeechRuntime(speech, scopedPolicy)
      customTools.push(previousSpeech.tool)
    }
    // A capability refresh rebuilds this factory on the same FD3 connection.
    const creation = options.noExtensions ? undefined : policy?.creation
    // Keep the compile-time flag at the dynamic import so Lite drops the entire chunk.
    if ((typeof __ONEIRON_CREATION__ === 'undefined' || __ONEIRON_CREATION__) && creation && await creation.enabled()) {
      const { createCreationTool } = await import('./creation-tool')
      customTools.push(createCreationTool((id, command) => {
        assertPolicyEpoch()
        return creation.call(id, command)
      }))
    }
    const toolOptions = capabilityPolicy?.initialize(customTools, defaultTools,
      () => services.resourceLoader.getSkills().skills)
    const created = await createAgentSessionFromServices({
      services, sessionManager, sessionStartEvent, ...toolOptions,
      ...(options.tools ? { tools: options.tools } : {}),
      model: selected?.model,
      thinkingLevel: selected?.thinkingLevel,
      scopedModels: scope.scopedModels,
      customTools
    })
    // createAgentSessionFromServices does not bind lifecycle hooks. Freeze the
    // SDK initial subset before RPC session_start can auto-activate MCP helpers.
    if (!capabilityPolicy) loadout.initialize(created.session.getActiveToolNames())
    parent = created.session
    bot?.bindPrivateStream(parent.agent)
    compactBot = bot?.compact
    reflectBot = bot?.reflect
    wakeBot = bot?.wake
    groupBot = bot?.group
    nativeTasks?.attach(parent)
    if (scopedPolicy) boundary = installPermissionExecutionBoundary(parent, previousSpeech?.policy ?? scopedPolicy, { cwd })
    models = services.modelRuntime
    identities.attach(parent, bot)
    timing.attach(parent)
    return { ...created, services, diagnostics: [...services.diagnostics, ...scope.diagnostics] }
  }
  const runtime = await createAgentSessionRuntime(createRuntime, { cwd: root, agentDir, sessionManager })
  desktopRuntime = runtime
  const dispose = runtime.dispose.bind(runtime)
  runtime.dispose = async () => {
    desktopRuntime = undefined
    policyEpoch = {}
    previousTasks?.retire()
    try { await previousSpeech?.shutdown() } finally {
      await dispose()
      await policy?.shutdown()
    }
  }
  return runtime
}
