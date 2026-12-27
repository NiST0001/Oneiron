import { EventEmitter } from 'node:events'
import type { WatchListener } from 'node:fs'
import { mkdir, mkdtemp, rename, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, onTestFinished, vi } from 'vitest'
import { createCreationDomain } from '../../../../src/host/native/business/creation'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import type { OpenProject } from '../../../../src/shared/creation'
import { deferred } from '../../support/deferred'

const watch = vi.hoisted(() => vi.fn())
vi.mock('node:fs', async original => ({ ...await original<typeof import('node:fs')>(), watch }))

class Handle extends EventEmitter {
  close = vi.fn(() => this.emit('close'))
}

async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-creation-watch-'))
  const handles: Handle[] = []
  const listen = (_path: string, _options: unknown, callback: WatchListener<string>) => {
    const handle = new Handle().on('change', callback)
    handles.push(handle)
    return handle
  }
  watch.mockReset().mockImplementation(listen)
  const committed = vi.fn()
  const domain = createCreationDomain({ userData: join(root, 'profile'), committed, changed() {},
    people: async () => [], actor: () => ({ kind: 'session', id: 'test', name: '测试' }) })
  let intentRevision = 0
  const send = (op: string, args: object) => domain.execute(op, args,
    { target: null, ownerId: 1, intentRevision: ++intentRevision, assertCurrent() {} })
  const create = async (name: string) => (await send('create', { directory: root, name }) as OpenProject).project
  const sync = vi.spyOn(CreationWorkspace.prototype, 'syncDisk').mockResolvedValue(undefined)
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  onTestFinished(async () => {
    await domain.shutdown?.()
    vi.useRealTimers()
    await rm(root, { recursive: true, force: true })
  })
  return { root, handles, listen, committed, domain, create, sync, send }
}

it('合并同批相对路径，复查与在途新变化接续，未知路径改为全量核对', async () => {
  const { create, handles, sync, committed } = await fixture()
  const { id, revision } = await create('甲')
  const scan = deferred<{ retry: boolean }>()
  sync.mockReturnValueOnce(scan.promise).mockResolvedValueOnce({ revision: revision + 1, notice: '有一项缺失' })
  const tree = handles[1]
  const file = join('图像', '素材', '甲.png')
  tree.emit('change', 'rename', file)
  await vi.advanceTimersByTimeAsync(299)
  tree.emit('change', 'change', file)
  tree.emit('change', 'rename', '乙.png')
  await vi.advanceTimersByTimeAsync(299)
  expect(sync).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(1)
  const first = new Set(['assets/图像/素材/甲.png', 'assets/乙.png'])
  tree.emit('change', 'rename', '丙.png')
  await vi.advanceTimersByTimeAsync(300)
  tree.emit('change', 'rename', '丁.png')
  expect(sync).toHaveBeenCalledOnce()
  expect(sync).toHaveBeenCalledWith(id, expect.any(Function), first)
  scan.resolve({ retry: true })
  await vi.advanceTimersByTimeAsync(300)
  expect(sync).toHaveBeenCalledTimes(2)
  expect(sync).toHaveBeenLastCalledWith(id, expect.any(Function), new Set([...first, 'assets/丙.png', 'assets/丁.png']))
  expect(committed).toHaveBeenCalledWith({ projectId: id, revision: revision + 1, notice: '有一项缺失' })
  tree.emit('change', 'change', null)
  tree.emit('change', 'rename', '丁.png')
  sync.mockRejectedValueOnce(new Error('目录读取失败'))
  await vi.advanceTimersByTimeAsync(300)
  expect(sync).toHaveBeenLastCalledWith(id, expect.any(Function), undefined)
  expect(committed).toHaveBeenLastCalledWith({ projectId: id, revision: revision + 1, notice: expect.stringContaining('目录读取失败') })
  tree.emit('change', 'change', '丁.png')
  await vi.advanceTimersByTimeAsync(300)
  expect(sync).toHaveBeenLastCalledWith(id, expect.any(Function), undefined)
  expect(committed).toHaveBeenLastCalledWith({ projectId: id, revision: revision + 1, notice: '' })
})

it('注册失败后定时核对，父目录与递归监听出错或 assets 替换后重新挂载', async () => {
  const { create, handles, listen, committed, sync } = await fixture()
  watch.mockImplementationOnce(listen).mockImplementationOnce(() => { throw new Error('监听资源不足') })
  const { id, revision } = await create('甲')
  expect(committed).toHaveBeenCalledWith({ projectId: id, revision, notice: expect.stringContaining('监听资源不足') })
  await vi.advanceTimersByTimeAsync(5000)
  expect(sync).toHaveBeenCalledWith(id, expect.any(Function), undefined)
  for (const source of ['parent', 'tree', 'assets', 'close']) {
    const [parent, tree] = handles.slice(-2)
    if (source === 'assets') parent.emit('change', 'rename', 'assets')
    else if (source === 'close') tree.emit('close')
    else (source === 'parent' ? parent : tree).emit('error', new Error('监听已断开'))
    await vi.advanceTimersByTimeAsync(300)
    expect(parent.close).toHaveBeenCalledOnce()
    expect(tree.close).toHaveBeenCalledOnce()
    expect(sync).toHaveBeenLastCalledWith(id, expect.any(Function), undefined)
    expect(handles.at(-1)).not.toBe(tree)
  }
  expect(sync).toHaveBeenCalledTimes(5)
  handles.at(-1)!.emit('change', 'change', '新图.png')
  await vi.advanceTimersByTimeAsync(300)
  expect(sync).toHaveBeenLastCalledWith(id, expect.any(Function), new Set(['assets/新图.png']))
})

it('实际替换 assets 后继续接收新树下的文件事件', async () => {
  const { root, create, sync } = await fixture()
  vi.useRealTimers()
  watch.mockImplementation((await vi.importActual<typeof import('node:fs')>('node:fs')).watch)
  const { id } = await create('甲')
  const assets = join(root, '甲', 'assets')
  await rename(assets, join(root, '移出'))
  const directory = join(assets, '图像', '素材')
  await mkdir(directory, { recursive: true })
  await vi.waitFor(() => expect(sync).toHaveBeenCalledWith(id, expect.any(Function), undefined), { timeout: 3000 })
  sync.mockClear()
  await writeFile(join(directory, '修改.png'), '测试')
  // Windows may coalesce parent directory notifications with the file write.
  await vi.waitFor(() => expect(sync.mock.calls.some(([project, , paths]) =>
    project === id && paths?.has('assets/图像/素材/修改.png'))).toBe(true), { timeout: 3000 })
})

it('切换和关闭创作释放旧监听，退出等待在途同步并丢弃迟到通知和复查', async () => {
  const { create, send, domain, sync, handles, committed } = await fixture()
  await create('甲')
  const old = handles[1]
  old.emit('change', 'change', '旧文件.png')
  await create('乙')
  old.emit('change', 'rename', '迟到.png')
  handles[3].emit('error', new Error('失效'))
  await send('configure', { enabled: false })
  await vi.advanceTimersByTimeAsync(5000)
  expect(sync).not.toHaveBeenCalled()
  expect(handles.every(handle => handle.close.mock.calls.length === 1)).toBe(true)
  await send('configure', { enabled: true })
  await create('丙')
  committed.mockClear()
  const scan = deferred<{ revision: number; retry: boolean }>()
  sync.mockReturnValueOnce(scan.promise)
  handles.at(-1)!.emit('change', 'rename', '新图.png')
  await vi.advanceTimersByTimeAsync(300)
  const closed = vi.fn()
  const shutdown = domain.shutdown!().then(closed)
  await vi.advanceTimersByTimeAsync(300)
  expect(closed).not.toHaveBeenCalled()
  scan.resolve({ revision: 2, retry: true })
  await shutdown
  await vi.advanceTimersByTimeAsync(5000)
  expect(sync).toHaveBeenCalledOnce()
  expect(committed).not.toHaveBeenCalled()
  expect(handles.every(handle => handle.close.mock.calls.length === 1)).toBe(true)
})
