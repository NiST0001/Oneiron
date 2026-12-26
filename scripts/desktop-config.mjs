// One-shot settings query from the installed native process. No application spawn here.
import { join } from 'node:path'
import { nativeDefaultWorkspace, nativeOneironDirectories, nativeWindowConfig, nativeWindowEnvironment,
  nativeWorkspaceArguments } from './native-dev-runtime.mjs'

async function configuration(args) {
  let defaults = false, directories
  const launch = nativeWorkspaceArguments(args, nativeWindowConfig({}), () => { defaults = true; return [] })
  if (launch.binary) throw new Error('--binary 仅用于开发启动或装配')
  if (defaults) {
    const { getAgentDir } = await import('../service/node_modules/@earendil-works/pi-coding-agent/dist/config.js')
    directories = nativeOneironDirectories(getAgentDir)
    const entries = ['agent-sidecar.mjs', 'agent-runtime.mjs'].map(name => join(import.meta.dirname, '../service', name))
    launch.argv.splice(1, 0, ...nativeDefaultWorkspace(entries, directories))
    if (!args.includes('--ui-preferences')) launch.argv.push('--ui-preferences', join(directories.userData, 'ui-preferences.local.json'))
  }
  // The native parent already has the host environment. Only send changes, never a copy of it.
  const env = nativeWindowEnvironment(launch, directories)
  const identity = key => process.platform === 'win32' ? key.toUpperCase() : key
  const retained = new Set(Object.keys(env).map(identity))
  const changes = Object.fromEntries(Object.entries(env).filter(([key, value]) => process.env[key] !== value))
  for (const key of Object.keys(process.env)) {
    if (!retained.has(identity(key))) changes[key] = null
  }
  return { argv: launch.argv, changes, defaults }
}

try {
  process.stdout.write(JSON.stringify(await configuration(process.argv.slice(2))))
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
