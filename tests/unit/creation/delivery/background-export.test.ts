import { mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setImmediate } from 'node:timers/promises'
import { expect, it, onTestFinished, vi } from 'vitest'
import { CreationQueue } from '../../../../src/host/native/business/creation-queue'
import { createCreationDomain } from '../../../../src/host/native/business/creation'
import { createNativeBusinessService } from '../../../../src/host/native/business/registry'
import * as atomic from '../../../../src/main/atomic-json-file'
import * as render from '../../../../src/main/creation/render'
import type { CreationActor, OpenProject } from '../../../../src/shared/creation'

const actor: CreationActor = { kind: 'session', id: 'editor', name: '剪辑' }
const sequence = { id: 'cut', name: '正片', width: 640, height: 360, fps: 25, fpsDen: 1, sampleRate: 48000 }

function gate() {
  let release!: () => void
  const wait = new Promise<void>(resolve => { release = resolve })
  return { wait, release }
}

it('代理生成期间可剪辑，清理缓存和退出等生成结束', async () => {
  const queue = new CreationQueue()
  const proxy = gate()
  const order: string[] = []
  const build = queue.enqueue('proxies.build', false, async () => {
    await proxy.wait
    order.push('built')
  })
  await queue.enqueue('video.edit', false, async () => { order.push('edit') })
  const clear = queue.enqueue('proxies.clear', false, async () => { order.push('clear') })
  const drain = queue.drain().then(() => order.push('drain'))
  await setImmediate()
  expect(order).toEqual(['edit'])
  proxy.release()
  await Promise.all([build, clear, drain])
  expect(order).toEqual(['edit', 'built', 'clear', 'drain'])
})

it('导出准备失败释放编辑队列，编码失败后下一项仍按顺序交付', async () => {
  const queue = new CreationQueue()
  const first = gate()
  const order: string[] = []
  const submit = (name: string) => queue.enqueue('render', true, async schedule => {
    order.push(name)
    if (name === 'invalid') throw new Error(name)
    return schedule!(async () => {
      order.push('encode:' + name)
      if (name === 'first') { await first.wait; throw new Error(name) }
      return name
    })
  })
  await expect(submit('invalid')).rejects.toThrow('invalid')
  const failed = expect(submit('first')).rejects.toThrow('first')
  const next = submit('next')
  await queue.write(async () => { order.push('edit') })
  expect(order).toEqual(['invalid', 'first', 'encode:first', 'next', 'edit'])
  first.release()
  await failed
  expect(await next).toBe('next')
  await queue.drain()
  expect(order.at(-1)).toBe('encode:next')
})

async function fixture() {
  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-background-export-'))
  const domain = createCreationDomain({ userData: join(cwd, 'profile'), changed() {}, people: async () => [actor], actor: () => actor })
  const service = createNativeBusinessService({ domains: [domain], ownerId: 1, assertCurrent() {}, assertTarget() {} })
  const first = gate(), second = gate()
  const files = [join(cwd, 'first.mp4'), join(cwd, 'second.mp4')]
  const source = join(cwd, 'source.mov')
  await writeFile(source, 'original')
  const started: string[] = []
  const plan = vi.spyOn(render, 'planExport').mockImplementation(() => ({
    sources: [source],
    async run(file) {
      started.push(file)
      await (file === files[0] ? first : second).wait
      expect(await readFile(this.sources[0], 'utf8')).toBe('original')
    }
  }))
  onTestFinished(async () => {
    first.release(); second.release()
    await service.shutdown()
    plan.mockRestore()
    await rm(cwd, { recursive: true, force: true })
  })
  let ticket = 0
  async function send<T = OpenProject>(operation: string, args: Record<string, unknown>) {
    const { payload } = await service.request(JSON.stringify({ domain: 'creation', target: null, operation, args, intentRevision: ++ticket }))
    expect(payload).not.toHaveProperty('error')
    return payload as T
  }
  const { project } = await send('create', { directory: cwd, name: '短片' })
  const projectId = project.id
  const cut = await send('sequences.save', { projectId, revision: project.revision, sequence })
  const scope = { projectId, revision: cut.project.revision, sequenceId: sequence.id }
  const edit = () => send('video.edit', { ...scope, action: 'markers.set', at: 4, name: '开场' })
  const tool = () => domain.call({ cwd }, { op: 'render', args: { ...scope, file: files[0] } })
  return { send, edit, tool, service, scope, first, second, started, files, source, plan }
}

it('窗口批量导出按顺序交付，期间可编辑，旧快照仅返回通知', async () => {
  const { send, edit, scope, first, second, started, files, source, plan } = await fixture()
  const outputs = files.map(file => ({ file, sequenceId: scope.sequenceId }))
  const delivery = send('render.batch', { ...scope, outputs })
  await vi.waitFor(() => expect(started).toEqual([files[0]]))
  const pinned = plan.mock.results[0].value.sources[0]
  expect(plan.mock.results[1].value.sources[0]).toBe(pinned)
  await rename(source, source + '.moved')
  await writeFile(source, 'replacement')
  const { project } = await edit()
  expect(project.revision).toBeGreaterThan(scope.revision)
  expect(started).toEqual([files[0]])
  first.release()
  await vi.waitFor(() => expect(started).toEqual(files))
  second.release()
  expect(await delivery).toEqual({ notice: '已导出 2 项' })
  await expect(readFile(pinned)).rejects.toMatchObject({ code: 'ENOENT' })
  const latest = await send('open', { projectId: scope.projectId })
  expect(latest.project.revision).toBe(project.revision)
  expect(latest.project.sequences[0].markers).toMatchObject([{ at: 4, name: '开场' }])
})

it('配置关闭等窗口单项导出结束后再写入偏好', async () => {
  const { send, scope, first, started, files } = await fixture()
  const delivery = send('render', { ...scope, file: files[0] })
  await vi.waitFor(() => expect(started).toEqual([files[0]]))
  const write = vi.spyOn(atomic, 'writeAtomicJson')
  onTestFinished(() => { write.mockRestore() })
  const configure = send('configure', { enabled: false })
  await setImmediate()
  expect(write).not.toHaveBeenCalled()
  first.release()
  expect(await delivery).toEqual({ notice: `已导出到 ${files[0]}` })
  expect(await configure).toMatchObject({ settings: { enabled: false } })
})

it('关闭连接等工具导出收尾，工具保留原工程结果', async () => {
  const { send, tool, service, scope, first, started, files } = await fixture()
  await send('grants.set', { projectId: scope.projectId, grants: [actor] })
  const delivery = tool()
  await vi.waitFor(() => expect(started).toEqual([files[0]]))
  const closed = vi.fn()
  const shutdown = service.shutdown().then(closed)
  await setImmediate()
  expect(closed).not.toHaveBeenCalled()
  first.release()
  const [result] = await Promise.all([delivery, shutdown])
  expect(result).toMatchObject({ project: { id: scope.projectId, revision: scope.revision }, notice: `已导出到 ${files[0]}` })
  expect(closed).toHaveBeenCalledOnce()
})
