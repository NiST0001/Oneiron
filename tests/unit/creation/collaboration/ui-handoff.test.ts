import { join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { createCreationDomain } from '../../../../src/host/native/business/creation'
import { createNativeBusinessService, nativeBusinessLane } from '../../../../src/host/native/business/registry'
import type { CreationActor, OpenProject } from '../../../../src/shared/creation'
import type { CreationProjectChange } from '../../../../src/shared/desktop-protocol/agent'
import { mediaRoot } from '../fixtures'

it('创作界面请求按授权、修订和请求编号交接，等待回执时允许窗口操作，关窗结束等待', async () => {
  const cwd = await mediaRoot('oneiron-ui-handoff-')
  const actor: CreationActor = { kind: 'session', id: 'chat', name: '协作会话' }
  const requests: NonNullable<CreationProjectChange['ui']>[] = []
  const options = { userData: join(cwd, 'profile'), actor: () => actor, people: async () => [actor], changed() {} }
  const domain = createCreationDomain({ ...options, committed({ ui }) { if (ui) requests.push(ui) } })
  const service = createNativeBusinessService({ domains: [domain], ownerId: 1, assertCurrent() {}, assertTarget() {} })
  onTestFinished(() => service.shutdown())
  let intentRevision = 0
  async function send(operation: string, args: object = {}) {
    return (await service.request(JSON.stringify({ domain: 'creation', target: null, operation, args, intentRevision: ++intentRevision }))).payload
  }
  const { project } = await send('create', { directory: cwd, name: '协作' }) as OpenProject
  const target = { projectId: project.id, revision: project.revision }
  const command = { op: 'ui.selection', args: target }
  const call = () => domain.call({ cwd }, command)
  expect(domain.operations).not.toContain('ui.selection')
  expect(domain.operations).not.toContain('jobs.search')
  expect(nativeBusinessLane('creation', 'ui.reply', null)).not.toBe(nativeBusinessLane('creation', 'open', null))
  await expect(domain.call({ cwd }, { op: 'ui.reply', args: target })).rejects.toThrow()
  await expect(call()).resolves.toMatchObject({ error: expect.any(String) })
  await send('grants.set', { ...target, grants: [actor] })
  await expect(domain.call({ cwd }, { op: command.op, args: { ...target, revision: target.revision + 1 } })).resolves.toMatchObject({ error: expect.any(String) })
  expect(requests).toHaveLength(0)

  const first = call(), second = call()
  await send('settings')
  expect(requests).toHaveLength(2)
  const [a, b] = requests
  expect(a).toMatchObject({ ...target, op: command.op, requestId: expect.any(String) })
  expect(a.requestId).not.toBe(b.requestId)
  const reply = (requestId: string, value: object) => send('ui.reply', { ...target, requestId, ...value })
  expect(await reply(a.requestId, { revision: target.revision + 1 })).toEqual({ acknowledged: false })
  expect(await reply(a.requestId, { projectId: 'other' })).toEqual({ acknowledged: false })
  const report = { assetIds: ['a'] }
  await Promise.all([reply(b.requestId, { error: '当前页已关闭' }), reply(a.requestId, { report })])
  expect(await second).toEqual({ error: '当前页已关闭' })
  expect(await first).toEqual({ ...target, report })
  expect(await reply(a.requestId, { report })).toEqual({ acknowledged: false })

  for (const op of ['ui.filter', 'ui.search', 'ui.graph', 'ui.play', 'ui.pause', 'ui.seek', 'ui.focus']) {
    const result = domain.call({ cwd }, { op, args: target })
    await send('settings')
    const request = requests.at(-1)!
    expect(request.op).toBe(op)
    await reply(request.requestId, { report: { op } })
    expect(await result).toEqual({ ...target, report: { op } })
  }

  const headless = createCreationDomain(options)
  onTestFinished(async () => { await headless.shutdown?.() })
  await expect(headless.call({ cwd }, command)).resolves.toMatchObject({ error: expect.any(String) })
  const pending = call()
  await send('settings')
  expect(requests).toHaveLength(10)
  domain.windowClosed()
  await expect(pending).resolves.toMatchObject({ error: expect.any(String) })
})
