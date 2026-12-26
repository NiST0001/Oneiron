import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { SessionManager } from '@earendil-works/pi-coding-agent'
import { expect, it } from 'vitest'

it('keeps default SDK session paths inside the temporary test agent directory', () => {
  const root = process.env.PI_CODING_AGENT_DIR!
  expect(root.startsWith(join(tmpdir(), 'oneiron-test-agent-'))).toBe(true)
  const path = SessionManager.create(process.cwd()).getSessionFile()!
  expect(dirname(dirname(path))).toBe(resolve(root, 'sessions'))
})
