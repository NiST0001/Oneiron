import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterAll } from 'vitest'

// Set the SDK default before suite imports. vi.unstubAllEnvs() should restore this root.
const previous = process.env.PI_CODING_AGENT_DIR
const root = mkdtempSync(join(tmpdir(), 'oneiron-test-agent-'))
process.env.PI_CODING_AGENT_DIR = root

afterAll(() => {
  if (previous === undefined) delete process.env.PI_CODING_AGENT_DIR
  else process.env.PI_CODING_AGENT_DIR = previous
  rmSync(root, { recursive: true, force: true })
})
