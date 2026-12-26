import { mkdir, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { duplexPair } from 'node:stream'
import { validateToolArguments, type JsonObject } from '@earendil-works/pi-ai'
import type { ExtensionToolContext } from '@earendil-works/pi-coding-agent'
import { expect, it, onTestFinished } from 'vitest'
import { attachPolicyOwnerPipe, connectPermissionRuntimeChannel } from '../../../../src/host/policy-pipe'
import { createCreationTool } from '../../../../src/main/agent/creation-tool'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import { permissionExecutionCategories, ToolPermissionStore } from '../../../../src/main/tool-permissions'
import type { CreationActor, CreationProject, OpenProject } from '../../../../src/shared/creation'
import { makeStaticPng } from '../../../fixtures/static-png'
import { hasMediaTools, mediaRoot } from '../fixtures'

const actor: CreationActor = { kind: 'session', id: 'editor', name: '剪辑' }
const sequence = { id: 'cut', name: '正片', width: 640, height: 360, fps: 25, fpsDen: 1, sampleRate: 48000 }
const marker = (at: number, name: string) => ({ op: 'video.edit', args: { sequenceId: sequence.id, action: 'markers.set', at, name } })

async function fixture() {
  const cwd = await mediaRoot('oneiron-video-actions-')
  const workspace = new CreationWorkspace(join(cwd, 'profile'))
  const guard = () => {}
  const window = async (op: string, args: JsonObject) => await workspace.run({ op, args }, guard) as OpenProject
  const { project } = await window('create', { directory: cwd, name: '短片' })
  const projectId = project.id
  const cut = await window('sequences.save', { projectId, revision: project.revision, sequence })
  const target = { projectId, revision: cut.project.revision, sequenceId: sequence.id }
  const grant = (grants: CreationActor[]) => workspace.run({ op: 'grants.set', args: { projectId, grants } }, guard)
  const [server, client] = duplexPair()
  const store = new ToolPermissionStore(() => cwd)
  const owner = attachPolicyOwnerPipe(server, { cwd, store, assertCurrent: guard, questions: async () => ({ timeoutMinutes: null }),
    authorize: async () => guard, creation: { enabled: () => true, call: command => workspace.run(command, guard, actor) } })
  const { channel, ready } = connectPermissionRuntimeChannel(client)
  onTestFinished(async () => { await channel.shutdown(); await owner.confirmProcessExit(); client.destroy(); await store.shutdown() })
  await Promise.all([owner.ready, ready])
  const tool = createCreationTool(channel.creation!.call)
  let serial = 0
  async function run(op: string, args: JsonObject) {
    const id = `video-${++serial}`
    const input = validateToolArguments(tool, { type: 'toolCall', name: tool.name, id, arguments: { op, args } })
    const categories = permissionExecutionCategories(tool.name, input, cwd)
    const { leaseId } = await channel.beginExecution({ cwd, toolName: tool.name, toolCallId: id, categories })
    try {
      const { content } = await tool.execute(id, input, undefined, undefined, {} as ExtensionToolContext)
      if (content[0].type !== 'text') throw new Error('缺少创作结果')
      return JSON.parse(content[0].text)
    } finally { await channel.endExecution(leaseId) }
  }
  return { run, grant, target, root: dirname(cut.entry.file), reopen: () => window('open', { projectId }) }
}

it('授权会话通过创作工具只读查询引用、导出预检和工程缓存', async () => {
  const { run, grant, target, root, reopen } = await fixture()
  await grant([actor])
  const folder = join(root, 'Cache', 'Posters')
  await mkdir(folder, { recursive: true })
  await writeFile(join(folder, 'test.bin'), 'abc')
  expect(permissionExecutionCategories('oneiron_creation', { op: 'video.inspect' }, root)).toEqual(['read', 'external'])
  for (const [mode, fields] of Object.entries({
    usage: { assets: [] }, preflight: { missing: [], pending: [], gaps: [] },
    cache: { files: 1, bytes: 3, folders: [{ folder: 'Posters', files: 1, bytes: 3 }] }
  })) {
    const report = await run('video.inspect', { ...target, mode })
    expect(report).toEqual({ videoReport: expect.objectContaining({ ...target, mode, ...fields }) })
  }
  expect((await reopen()).project.revision).toBe(target.revision)
})

it('工具单独写入标记，批量标记只占一个修订和撤销步骤', async () => {
  const { run, grant, target, reopen } = await fixture()
  await grant([actor])
  const { projectId } = target
  const first: CreationProject = await run('video.edit', { ...target, ...marker(4, '开场').args })
  expect(first.sequences[0].markers).toMatchObject([{ at: 4, name: '开场' }])
  const batch = { projectId, revision: first.revision, edits: [marker(8, '转场'), marker(12, '收尾')] }
  const edited = await run('batch', batch)
  expect(edited.revision).toBe(first.revision + 1)
  expect((await reopen()).project.sequences[0].markers).toMatchObject([
    { at: 4, name: '开场' }, { at: 8, name: '转场' }, { at: 12, name: '收尾' }
  ])
  const undone = await run('undo', { projectId, revision: edited.revision })
  expect(undone).toMatchObject({ sequences: first.sequences, canRedo: true })
  expect((await reopen()).project.sequences).toEqual(first.sequences)
})

it.runIf(hasMediaTools)('授权工具跨轨批量应用动画、复制属性和分组，失败整批回滚，成功整批撤销', async () => {
  const { run, grant, target, root, reopen } = await fixture()
  await grant([actor])
  const { projectId, sequenceId } = target
  const file = join(dirname(root), '画面.png')
  await writeFile(file, makeStaticPng(64, 32))
  const library: CreationProject = await run('assets.import', { projectId, revision: target.revision, paths: [file] })
  const assetId = library.assets[0].id
  const clip = (id: string, start: number, duration: number) => ({ id, assetId, start, duration, offset: 0 })
  const before: CreationProject = await run('sequences.save', { projectId, revision: library.revision, sequence: { ...sequence, tracks: [
    { id: 'main', kind: 'video', clips: [{ ...clip('a', 0, 50), x: 12 }, clip('c', 50, 50)] },
    { id: 'overlay', kind: 'video', clips: [{ ...clip('b', 10, 25), y: 8 }] }
  ] } })
  const video = (action: string, args: JsonObject) => ({ op: 'video.edit', args: { sequenceId, action, ...args } })
  const clipIds = ['a', 'b']
  const curve = [0.2, 0, 0.8, 1]
  const edited: CreationProject = await run('batch', { projectId, revision: before.revision, edits: [
    video('keyframes.preset', { clipIds, preset: 'fadeIn', curve }),
    video('keyframes.set', { clipId: 'a', property: 'x', at: 5, value: 24, ease: 'hold' }),
    video('clips.copyAttributes', { sourceClipId: 'a', clipIds: ['b', 'c'], properties: ['x'] }),
    video('clips.group', { clipIds, groupId: 'scene' })
  ] })
  expect(edited.revision).toBe(before.revision + 1)
  const x = [{ at: 5, value: 24, ease: 'hold' }]
  const fade = (at: number) => [{ at: 0, value: 0, ease: 'bezier', curve }, { at, value: 1 }]
  const [main, overlay] = edited.sequences[0].tracks
  expect(main.clips[0]).toMatchObject({ id: 'a', groupId: 'scene', x: 12, animation: { x, opacity: fade(49) } })
  expect(overlay.clips[0]).toMatchObject({ id: 'b', start: 10, groupId: 'scene', x: 12, y: 8, animation: { x, opacity: fade(24) } })
  expect(main.clips[1]).toMatchObject({ id: 'c', start: 50, x: 12 })
  expect(main.clips[1].animation).toEqual({ x })
  expect(main.clips[1].groupId).toBeUndefined()

  const revision = edited.revision
  await expect(run('batch', { projectId, revision, edits: [
    video('clips.ungroup', { clipIds }),
    video('keyframes.preset', { clipIds, preset: 'zoomIn', end: 30 }) // 第二段只有 25 帧
  ] })).rejects.toThrow('Policy owner denied operation')
  const persisted = (await reopen()).project
  expect(persisted.revision).toBe(revision)
  expect(persisted.sequences).toEqual(edited.sequences)
  const undone = await run('undo', { projectId, revision })
  expect(undone).toMatchObject({ canRedo: true, sequences: before.sequences })
  expect((await reopen()).project.sequences).toEqual(before.sequences)
})

it('同 ID 的智能体授权与会话分开，撤权后原工具也失去查询和写入资格', async () => {
  const { run, grant, target, reopen } = await fixture()
  const inspect = () => run('video.inspect', { ...target, mode: 'usage' })
  await grant([{ ...actor, kind: 'bot' }])
  await expect(inspect()).rejects.toThrow('Policy owner denied operation')
  await grant([actor])
  await expect(inspect()).resolves.toMatchObject({ videoReport: target })
  await grant([])
  await expect(inspect()).rejects.toThrow('Policy owner denied operation')
  const edit = marker(1, '临时标记')
  await expect(run(edit.op, { ...target, ...edit.args })).rejects.toThrow('Policy owner denied operation')
  await expect(run('batch', { projectId: target.projectId, revision: target.revision, edits: [edit] })).rejects.toThrow('Policy owner denied operation')
  await expect(run('undo', { projectId: target.projectId, revision: target.revision })).rejects.toThrow('Policy owner denied operation')
  expect((await reopen()).project.revision).toBe(target.revision)
})
