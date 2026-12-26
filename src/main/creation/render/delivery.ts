import { constants } from 'node:fs'
import { copyFile, link, mkdir, mkdtemp, rm } from 'node:fs/promises'
import { dirname, extname, join } from 'node:path'
import type { CreationCommand, CreationGuard, OpenProject } from '../../../shared/creation'
import { planExport, type RenderProgress } from '../render'

export type ScheduleExport = (run: () => Promise<string>) => Promise<string>

// Keep names stable across library moves, relinks and undo. Pin each input once
// per batch, on the project volume. Other volumes can require a physical copy.
async function pin(file: string, target: string) {
  try { await link(file, target) }
  catch (error) {
    if (!['EXDEV', 'ENOTSUP', 'EPERM', 'EMLINK'].includes((error as NodeJS.ErrnoException).code ?? '')) throw error
    await copyFile(file, target, constants.COPYFILE_FICLONE)
  }
}

export async function deliver(open: OpenProject, { op, args }: CreationCommand, guard: CreationGuard,
  progress?: RenderProgress, schedule?: ScheduleExport) {
  const batch = op === 'render.batch'
  const outputs = batch ? args.outputs : [args]
  if (!Array.isArray(outputs) || !outputs.length) throw new Error('请添加导出项')
  const total = outputs.length
  const assets = new Map(open.project.assets.map(asset => [asset.id, asset]))
  const pinned = new Map<string, string>()
  const jobs: (() => Promise<void>)[] = []
  let folder: string | undefined
  try {
    for (const output of outputs) {
      guard()
      try {
        const plan = planExport(open, output.sequenceId, output, assets)
        if (schedule) {
          for (const [index, file] of plan.sources.entries()) {
            let path = pinned.get(file)
            if (!path) {
              if (!folder) {
                const cache = join(dirname(open.entry.file), 'Cache')
                await mkdir(cache, { recursive: true })
                folder = await mkdtemp(join(cache, 'export-'))
              }
              path = join(folder, `${pinned.size}${extname(file)}`)
              await pin(file, path)
              pinned.set(file, path)
            }
            plan.sources[index] = path
          }
        }
        const file = output.file
        jobs.push(() => plan.run(file, batch ? undefined : progress))
      } catch (error) {
        // Preserve the existing partial-success contract for late invalid items.
        jobs.push(async () => { throw error })
        break
      }
    }
    async function run() {
      for (const [index, job] of jobs.entries()) {
        guard()
        try { await job() } catch (error) {
          if (!batch) throw error
          throw new Error(`已导出 ${index} 项，第 ${index + 1} 项失败：${error instanceof Error ? error.message : error}`)
        }
        if (batch) progress?.(index + 1, total)
      }
      return batch ? `已导出 ${jobs.length} 项` : `已导出到 ${args.file}`
    }
    return await (schedule ? schedule(run) : run())
  } finally {
    if (folder) await rm(folder, { recursive: true, force: true })
  }
}
