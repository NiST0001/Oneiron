// Explicit internal entry. The native launcher continues to use its diagnostic sidecar.
import { isMainThread } from 'node:worker_threads'
import { serveUsageWorker } from './agent-service/usage-worker'
import { parseAgentSidecarOptions } from './agent-sidecar-options'

// stdout is owned exclusively by framed desktop IPC, including Bridge logs.
console.log = console.error
console.info = console.error

async function main(): Promise<void> {
  const paths = parseAgentSidecarOptions(process.argv.slice(2))
  if (process.stdin.isTTY || process.stdout.isTTY) throw new Error('Expected private pipes and explicit host paths')
  const { serveAgentPipe } = await import('./agent-pipe')
  if (!paths.readOnly) paths.usageWorkerEntry = import.meta.url
  await serveAgentPipe(process.stdin, process.stdout, paths)
}
if (!isMainThread) serveUsageWorker()
else void main().catch(() => {
  process.exitCode = 1
  process.stdin.destroy(); process.stdout.destroy()
  process.stderr.write('Oneiron Agent sidecar failed; diagnose retained resources before retrying.\n')
})
