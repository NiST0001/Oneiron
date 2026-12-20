// Test-only SDK RPC entry. Production never selects this provider or entrypoint.
import { existsSync, watchFile, unwatchFile, unlinkSync, writeSync } from 'node:fs'
import { realpath } from 'node:fs/promises'
import { isAbsolute, join, relative, resolve } from 'node:path'
import { tmpdir } from 'node:os'
import { fauxAssistantMessage, fauxToolCall } from '@earendil-works/pi-ai/providers/faux'
import { createProvider, getCurrentTools } from '@earendil-works/pi-ai'
import { getAgentDir, ModelRuntime, runRpcMode } from '@earendil-works/pi-coding-agent'
import { createOneironRuntime } from '../../src/main/agent/runtime-host'
import { runRuntimeLifecycle } from '../../src/main/agent/runtime-lifecycle'
import { createP1AgentProvider } from './p1-agent-provider'

// stdout is reserved for SDK RPC, including runtime construction.
console.log = console.error
console.info = console.error

async function createFixtureRuntime() {
  const temporary = await realpath(tmpdir())
  const insideTemporary = (path: string) => {
    const within = relative(temporary, path)
    return !!within && within !== '..' && !within.startsWith(`..${process.platform === 'win32' ? '\\' : '/'}`) && !isAbsolute(within)
  }
  const root = await realpath(process.cwd())
  const configuredDir = process.env.PI_CODING_AGENT_DIR
  if (!configuredDir || !isAbsolute(configuredDir) || process.env.ONEIRON_POLICY_OWNER_REQUIRED !== '1') {
    throw new Error('Fixture requires an explicit temporary SDK root and policy owner')
  }
  const agentDir = await realpath(configuredDir)
  if (!insideTemporary(root) || !insideTemporary(agentDir) || resolve(getAgentDir()) !== agentDir
    || await realpath(join(root, 'fixture.txt')) !== join(root, 'fixture.txt')) {
    throw new Error('Fixture requires canonical temporary paths')
  }
  if (process.env.ONEIRON_BOT_SESSION === '1') {
    const trigger = join(root, 'drop-policy-pipe')
    watchFile(trigger, { persistent: false, interval: 50 }, stat => {
      if (!stat.size) return
      unwatchFile(trigger)
      unlinkSync(trigger)
      // A bad frame on the fixture's own FD3 leaves the SDK process alive.
      writeSync(3, Buffer.alloc(4, 255))
    })
  }
  const core = createP1AgentProvider(process.env.ONEIRON_BOT_SESSION === '1' ? [] : [
    { name: 'read', path: 'fixture.txt' },
    { name: 'write', path: 'result.txt', content: 'P1 fixture result\n' },
    { name: 'bash', command: 'cat fixture.txt' }
  ])
  if (process.env.ONEIRON_BOT_SESSION === '1') {
    // Even the first understanding call waits until the host has returned Send.
    const release = join(root, 'send-accepted')
    core.setResponses([async () => {
      while (!existsSync(release)) await new Promise(resolve => setTimeout(resolve, 25))
      return fauxAssistantMessage('P1 fixture complete')
    }, fauxAssistantMessage('decision'), context => {
      const names = getCurrentTools(context.messages).map(tool => tool.name)
      if (!['oneiron_sessions', 'oneiron_creation', 'read'].every(name => names.includes(name)) || names.includes('write')) {
        return fauxAssistantMessage('Unexpected action tools: ' + names.join(', '))
      }
      return fauxAssistantMessage([fauxToolCall('oneiron_creation', { op: 'home' }, { id: 'action-home' })], { stopReason: 'toolUse' })
    }, fauxAssistantMessage('P1 fixture complete')])
  }
  const models = await ModelRuntime.create({ authPath: join(agentDir, 'auth.json'), modelsPath: null, allowModelNetwork: false, refreshOnCreate: false })
  models.registerNativeProvider(createProvider({
    id: core.provider, auth: { apiKey: { name: 'fixture', resolve: async () => ({ auth: {} }) } },
    models: core.models, api: { stream: core.stream, streamSimple: core.streamSimple }
  }))
  return createOneironRuntime(process.argv.slice(2), root, { modelRuntime: models })
}

void runRuntimeLifecycle(createFixtureRuntime, async (runtime) => {
  for (const diagnostic of runtime.diagnostics) console.error(`[oneiron fixture] ${diagnostic.message}`)
  await runRpcMode(runtime)
}).then((result) => {
  if (result.runFailed) console.error('[oneiron fixture] Startup failed:', result.error)
  if (result.cleanupFailed) console.error('[oneiron fixture] Runtime cleanup failed.')
  if (result.runFailed || result.cleanupFailed) process.exit(1)
})
