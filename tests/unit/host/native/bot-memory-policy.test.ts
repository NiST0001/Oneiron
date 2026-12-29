import { expect, it } from 'vitest'
import { memoryPolicy } from '../../../../src/main/bots/feedback/memory-policy'
import { botSettings, toolMind } from '../../../../src/shared/bots'

const embedding = { identifier: 'local', modelRevision: '1', port: 1234 }

it('preserves legacy extraction defaults and independent explicit switches', () => {
  const settings = botSettings('cognition')
  const policy = () => memoryPolicy({ settings, embedding })
  delete settings.autoMemory
  expect(policy()).toMatchObject({ automatic: true, canRequest: false })
  settings.autoMemory = false
  expect(policy()).toMatchObject({ automatic: false, canRequest: true })
  settings.modelMemory = false
  expect(policy()).toMatchObject({ automatic: false, canRequest: false, available: true })
  settings.autoMemory = settings.modelMemory = true
  expect(policy()).toMatchObject({ automatic: true, canRequest: true })
  expect(memoryPolicy({ settings, embedding: null })).toMatchObject({ enabled: true, available: false, automatic: false, canRequest: false })
  settings.mind = { ...toolMind, memory: false }
  expect(policy()).toMatchObject({ enabled: false, available: false, automatic: false, canRequest: false })
})

it('uses the extraction model for ordinary automatic memory', () => {
  const settings = botSettings('direct')
  expect(memoryPolicy({ settings, embedding }).automatic).toBe(false)
  settings.memoryProfile.model = { provider: 'local', id: 'extract' }
  expect(memoryPolicy({ settings, embedding })).toMatchObject({ automatic: true, canRequest: false })
  expect(memoryPolicy({ settings, embedding: null }).automatic).toBe(false)
})
