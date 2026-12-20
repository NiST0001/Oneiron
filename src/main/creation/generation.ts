import { createHash, randomUUID } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { unlink } from 'node:fs/promises'
import { dirname, join, relative } from 'node:path'
import type { Asset, CreationGuard, GenerationInput, GenerationJob, OpenProject, Track } from '../../shared/creation'
import { importAssets, original } from './assets'
import { assetFolders, defaultCanvas, resultFolder, videoFolder } from './folders'
import { isVisualProvider, prepareVisual, runVisual } from './providers'
import { comfyModels } from './providers/comfyui'
import { elevenlabs } from './providers/elevenlabs'
import { executeService, Request } from './providers/services'
import { evoRequest } from './providers/evolink/request'
import { resolveGenerationInput } from './entities'
import type { CreationProjects } from './projects'
import { owner, subject } from './lanes'
import { findNode, nodeInputs } from './nodes'
import { compileTrack } from './storyboard'
import { framesToSeconds, secondsToFrames, selectVersion } from './timeline'

// Pending jobs keep the local cut they were prepared against, including across restarts.
type Job = GenerationJob & { selectionAtPrepare?: Pick<Track, 'selectedId' | 'preview'> }

function sourceTrack({ project }: OpenProject, { sequenceId, trackId, kind }: GenerationInput) {
  const index = project.sequences.findIndex(s => s.id === sequenceId)
  const sequence = project.sequences[index]
  const track = sequence && subject(sequence, trackId)
  if ((kind === 'video' && track?.kind === 'aiVideo') || (kind === 'audio' && track?.kind === 'aiAudio')) {
    return { index, sequence, track }
  }
}

type Source = GenerationInput & Pick<Track, 'modelSpec'>
type Recipe = Pick<Job, 'clipName' | 'input' | 'references' | 'remote' | 'selectionAtPrepare' | 'draft'> & { issue?: string }

async function recipe(open: OpenProject, source: Source, preview = false): Promise<Recipe> {
  const { project } = open
  const { sequenceId, trackId, kind, provider, prompt, assetIds = [], model, size, quality, duration, ratio, resolution, voice, mode } = source
  const entities = source.entities?.map(({ entityId, variantId }) => ({ entityId, variantId }))
  const { effort, seed, generateAudio } = source
  let request: GenerationInput = { kind, provider, prompt, assetIds, entities, model, size, quality, duration, ratio, resolution,
    voice, mode, effort, seed, generateAudio, options: source.options }
  if (sequenceId || trackId) {
    if (!sequenceId || !trackId) throw new Error('请选择视频和生成片段')
    request = compileTrack(project, sequenceId, trackId)
    if (provider !== request.provider || kind !== request.kind) throw new Error('生成服务或类型与生成片段不符')
  }
  if (kind === 'audio' ? provider !== 'local' : !isVisualProvider(provider)) {
    throw new Error('图像和视频请选当前生成服务，声音仅支持本地编排')
  }
  const take = trackId ? sourceTrack(open, request) : undefined
  // Render the storyboard frames into one MP4. Only extras and entity media travel alongside it.
  if (request.mode === 'animatic' && take) request.assetIds = [...new Set(take.track.director?.animaticAssetIds)]
  const input = resolveGenerationInput(project, request)
  if (!input.prompt.trim()) throw new Error('请填写生成描述')
  if (input.mode !== 'tts') delete input.voice
  let storyboard: Asset | undefined
  if (input.mode === 'animatic' && take && sequenceId && trackId) {
    // The model checks the number and kind of references. Only an actual job
    // needs a rendered file and a permanent project asset.
    if (preview) {
      const { width, height } = take.sequence
      storyboard = { id: '@animatic', kind: 'video', name: '无声分镜视频', width, height, duration: input.duration,
        path: '', updatedAt: 0, folder: '', tags: [] }
    } else {
      const { renderAnimatic } = await import('./render')
      const file = await renderAnimatic(open, sequenceId, trackId)
      storyboard = (await importAssets(open, [file], videoFolder(sequenceId)))[0]
    }
    input.assetIds.unshift(storyboard.id)
  }
  const assets = new Map(project.assets.map(asset => [asset.id, asset]))
  const references = input.assetIds.map((id, i) => original(i === 0 && storyboard ? storyboard : assets.get(id)!))
  const job: Recipe = { input }
  if (!trackId && (request.prompt !== input.prompt || assetIds.length !== input.assetIds.length)) {
    job.draft = { prompt: request.prompt, assetIds: [...assetIds] }
  }
  if (references.length) job.references = references
  if (take) {
    const { track, sequence } = take
    if (track.name?.trim()) job.clipName = track.name.trim()
    // A whole-second cut at fractional fps still maps back to that exact integer second.
    if (kind === 'video') {
      const seconds = Math.round(framesToSeconds(sequence, track.duration))
      if (secondsToFrames(sequence, seconds) === track.duration) input.duration = seconds
    }
    if (track.selectedId || track.preview) job.selectionAtPrepare = { selectedId: track.selectedId, preview: track.preview }
  }
  if (provider !== 'local') {
    try {
      const selected = (provider === 'comfyui' || provider === 'comfyui-cli') && input.kind !== 'audio'
        ? (await comfyModels(input.kind, input.model, provider))[0] : take?.track.modelSpec ?? source.modelSpec
      if ((provider === 'comfyui' || provider === 'comfyui-cli') && !selected) throw new Error('请按输出类型重新选择 ComfyUI 工作流')
      job.remote = { mode: prepareVisual(input, references, selected) }
    }
    catch (error) {
      if (!preview) throw error
      job.issue = (error as Error).message
    }
  }
  return job
}

async function prepare(open: OpenProject, source: Source, origin: string): Promise<Job> {
  const plan = await recipe(open, source)
  return { ...plan, id: randomUUID(), createdAt: Date.now(), origin, status: 'draft' }
}

function videoSource({ project }: OpenProject, args: Record<string, unknown>): GenerationInput {
  const { sequenceId, trackId, provider } = args
  if (typeof sequenceId !== 'string' || typeof trackId !== 'string' || !sequenceId || !trackId
    || !isVisualProvider(provider)) throw new Error('请选择视频生成片段和服务')
  const sequence = project.sequences.find(s => s.id === sequenceId)
  if (sequence && owner(sequence, trackId)?.locked) throw new Error('请先解锁生成片段所在轨道')
  return { sequenceId, trackId, provider, kind: 'video', prompt: '', assetIds: [] }
}

function nodeSource(open: OpenProject, node: ReturnType<typeof findNode>): Source {
  const { provider, model, modelSpec, size, quality, duration, ratio, resolution, generateAudio, options, effort, mode } = node.settings
  return { kind: node.kind, provider, prompt: node.prompt, assetIds: nodeInputs(open.project, node).map(a => a.id),
    model, modelSpec, size, quality, duration, ratio, resolution, generateAudio, options, effort, mode }
}

function visualSource(open: OpenProject, args: Record<string, unknown>) {
  if (args.nodeId === undefined) return videoSource(open, args)
  const node = findNode(open.project, args.nodeId)
  if (node.kind === 'audio') throw new Error('请选择对应类型的节点')
  return nodeSource(open, node)
}

async function prepareNode(open: OpenProject, id: unknown, origin: string, direct: boolean) {
  const node = findNode(open.project, id)
  if (direct && node.kind === 'audio') throw new Error('直接生成仅支持图像和视频')
  const job = await prepare(open, nodeSource(open, node), origin)
  job.nodeId = node.id
  job.canvasId = node.canvasId ?? defaultCanvas.id
  return job
}

export async function previewGeneration(open: OpenProject, args: Record<string, unknown>) {
  const { input, references, remote, issue } = await recipe(open, visualSource(open, args), true)
  // Apply the same reference tags and prompt options as the upload route.
  const submissionPrompt = !issue && (input.provider === 'evolink' || input.provider === 'evolink-cli')
    ? evoRequest(input, references ?? [], dirname(open.entry.file)).body({}).prompt : input.prompt
  return { input, references, remote, issue, submissionPrompt }
}

function requestView(open: OpenProject, job: Job): OpenProject {
  return job.references ? { entry: open.entry, project: { ...open.project, assets: job.references } } : open
}

function finish(open: OpenProject, job: Job, assets: Asset[]) {
  const [asset] = assets
  const folder = resultFolder(job)
  for (const item of assets) {
    item.jobId = job.id
    if (folder) item.folderId = folder
  }
  job.status = 'done'
  job.outputId = asset.id
  if (assets.length > 1) job.outputIds = assets.map(item => item.id)
  delete job.error
  const { sequenceId, trackId } = job.input
  if (!sequenceId || !trackId) return
  const previous = job.selectionAtPrepare
  delete job.selectionAtPrepare
  const target = sourceTrack(open, job.input)
  if (target && !owner(target.sequence, trackId)?.locked) {
    const { index, sequence, track } = target
    // A later choice owns both the picture and its paired sound. Add this take without re-pairing.
    if (track.selectedId !== previous?.selectedId || !!track.preview !== !!previous?.preview) {
      const versions = [...(track.versions ?? []), asset.id]
      const revised = { ...track, versions }
      const tracks = sequence.tracks.map(t => t === track ? revised : t.generations?.includes(track)
        ? { ...t, generations: t.generations.map(g => g === track ? revised : g) } : t)
      open.project.sequences[index] = { ...sequence, tracks, updatedAt: Date.now() }
      return
    }
  }
  try { selectVersion(open.project, sequenceId, trackId, asset.id) }
  catch (error) { job.error = `结果已入库，片段未切换版本：${(error as Error).message}` }
}

async function importResult(open: OpenProject, job: Job, files: string[]) {
  if (job.input.kind === 'image' && files.length > 1) {
    // Different download paths can carry the same original. Keep the first in delivery order.
    const originals = new Map<string, string>()
    for (const file of files) {
      const hash = createHash('sha256')
      for await (const chunk of createReadStream(file)) hash.update(chunk)
      const key = hash.digest('hex')
      if (!originals.has(key)) originals.set(key, file)
    }
    files = [...originals.values()]
    if (job.remote?.count) job.remote.count = String(files.length)
  }
  const folder = resultFolder(job)
  const assets = await importAssets(open, files, folder && assetFolders(open.project).has(folder) ? folder : undefined)
  if (assets.some(asset => asset.kind !== job.input.kind)) {
    open.project.assets.splice(-assets.length)
    for (const asset of assets) await unlink(join(dirname(open.entry.file), asset.path))
    throw new Error('导入的文件类型与原任务不符')
  }
  finish(open, job, assets)
}

async function execute(open: OpenProject, job: Job, action: 'confirm' | 'status', guard: CreationGuard) {
  const view = requestView(open, job)
  const result = job.input.provider === 'elevenlabs' || job.input.provider === 'elevenlabs-cli'
    ? await executeService(elevenlabs, new Request(view, job, action, guard))
    : await runVisual(view, job, action, guard)
  await applyVisual(open, job, result, action === 'confirm')
}

async function applyVisual(open: OpenProject, job: Job, result: Awaited<ReturnType<typeof runVisual>>, deliver: boolean) {
  job.status = result.status
  if (result.remote) job.remote = result.remote
  job.error = result.error
  const files = result.files ?? (result.file ? [result.file] : [])
  if (deliver && files.length) {
    try {
      await importResult(open, job, files)
    } catch {
      job.status = 'submitted'
      job.error = `结果未入库，请核对已取回的原件：${relative(dirname(open.entry.file), files[0])}`
    }
  }
}

// Query and download outside the edit queue. Only the returned commit touches the project.
export async function collectVisual(projects: CreationProjects, entry: OpenProject['entry'], source: Job, guard: CreationGuard) {
  const open = await projects.readEntry(entry)
  const current = (view: OpenProject) => view.project.jobs.find(j => j.id === source.id && j.status === 'submitted'
    && j.remote?.runId === source.remote?.runId && j.remote?.threadId === source.remote?.threadId
    && j.remote?.taskId === source.remote?.taskId)
  const job = current(open)
  if (!job) return
  const view = requestView(open, job)
  let result = job.remote?.ready === 'true' ? undefined : await runVisual(view, job, 'status', guard)
  if (!result || (result.status === 'submitted' && !result.error && result.remote?.ready === 'true')) {
    guard()
    result = await runVisual(view, { ...job, remote: result?.remote ?? job.remote }, 'confirm', guard)
  }
  const receipt = result
  return async () => {
    guard()
    const latest = await projects.open(entry.id)
    const target = current(latest)
    if (!target) return
    const previous = JSON.stringify(target)
    await applyVisual(latest, target, receipt, true)
    if (previous === JSON.stringify(target)) return { job: target }
    guard()
    const saved = await projects.checkpoint(latest)
    return { job: target, revision: saved.project.revision }
  }
}

/** The caller owns the serialized project and revision. Checkpoints record facts outside
 * the undo stack. Commit each item separately so a later failure leaves earlier work intact. */
export async function runGeneration(projects: CreationProjects, open: OpenProject, op: string, args: Record<string, unknown>,
  origin: string, guard: CreationGuard): Promise<OpenProject> {
  guard()
  const { project } = open
  open = { ...open, project: { ...project, jobs: [...project.jobs], assets: [...project.assets], sequences: [...project.sequences] } }
  if (op === 'generate.prepare' && args.nodeId !== undefined) {
    const job = await prepareNode(open, args.nodeId, origin, false)
    guard()
    open.project.jobs.push(job)
    return projects.checkpoint(open)
  }
  if (op === 'generate.prepare') {
    if (!Array.isArray(args.inputs) || !args.inputs.length) throw new Error('请提供生成内容')
    for (const input of args.inputs) {
      open.project.jobs.push(await prepare(open, input, origin))
      guard()
    }
    return projects.checkpoint(open)
  }
  const assistant = op === 'generate.submit'
  if (!assistant && op !== 'generate.status' && origin !== 'window') throw new Error('请在创作窗口确认、取消任务或关联原件')
  if (op === 'generate.attach') {
    const index = project.jobs.findIndex(job => job.id === args.id)
    const original = project.jobs[index]
    const local = original?.input.provider === 'local' && original.status === 'draft'
    const visual = original && (isVisualProvider(original.input.provider) || original.input.provider === 'elevenlabs' || original.input.provider === 'elevenlabs-cli')
    const manual = visual && (original.status === 'unknown' || original.status === 'submitted' && original.remote?.ready === 'true')
    if (!local && !manual) throw new Error('请选择本地声音草案或先查询原任务')
    if (typeof args.path !== 'string' || !args.path.trim()) throw new Error('请填写本机原件路径')
    const job = { ...original, remote: { ...original.remote, delivery: 'manual' } }
    await importResult(open, job, [args.path])
    open.project.jobs[index] = job
    return projects.checkpoint(open)
  }
  if (!assistant && op !== 'generate.confirm' && op !== 'generate.cancel' && op !== 'generate.status') throw new Error('未知生成操作')
  // Direct submissions first persist the pre-dispatch receipt, never an intermediate draft.
  const image = args.image as Source | undefined
  const direct = assistant || (op === 'generate.confirm' && (image !== undefined || args.trackId !== undefined || args.nodeId !== undefined))
  let ids = args.ids
  if (direct) {
    let job: Job
    if (args.nodeId !== undefined) {
      job = await prepareNode(open, args.nodeId, origin, true)
    } else {
      if (!assistant && image !== undefined && image?.kind !== 'image') throw new Error('图像页只生成图片')
      const source = assistant ? args.input as Source : image ?? videoSource(open, args)
      if (assistant && source?.kind !== 'image' && source?.kind !== 'video') throw new Error('直接生成仅支持图像和视频')
      job = await prepare(open, source, origin)
    }
    open.project.jobs.push(job)
    ids = [job.id]
  }
  if (!Array.isArray(ids) || !ids.length) throw new Error('请选择生成任务')
  const byId = new Map(open.project.jobs.map((job, i) => [job.id, i]))
  const indices = [...new Set(ids)].map(id => {
    const index = byId.get(id)
    if (index === undefined) throw new Error(`找不到生成任务：${id}`)
    return index
  })
  if (op === 'generate.cancel') {
    const chosen = new Set(indices)
    const kept = open.project.jobs.filter(({ status }, i) => !chosen.has(i) || (status !== 'draft' && status !== 'quoted'))
    if (kept.length === open.project.jobs.length) return open
    open.project.jobs = kept
    return projects.checkpoint(open)
  }
  const action = op === 'generate.status' ? 'status' : 'confirm'
  for (const index of indices) {
    const job = { ...open.project.jobs[index] }
    const { provider } = job.input
    const audio = op === 'generate.confirm' && (args.audioProvider === 'elevenlabs' || args.audioProvider === 'elevenlabs-cli') && indices.length === 1
      && job.status === 'draft' && provider === 'local' && job.input.kind === 'audio'
    if (audio) {
      if (job.input.assetIds.length) throw new Error('ElevenLabs 仅发送文字，请移除参考原件')
      job.input = { ...job.input, provider: args.audioProvider === 'elevenlabs-cli' ? 'elevenlabs-cli' : 'elevenlabs', model: job.input.mode === 'tts' ? 'eleven_multilingual_v2'
        : job.input.mode === 'sfx' ? 'eleven_text_to_sound_v2' : 'music' }
    } else if (!isVisualProvider(provider)) continue
    const submit = job.status === 'draft' && action === 'confirm'
    const retrieve = job.status === 'submitted' && job.remote?.ready === 'true'
    if (action === 'status' ? !['submitted', 'unknown'].includes(job.status) : !submit && !retrieve) continue
    guard()
    // A lost submit receipt must not turn the next click into a second paid request.
    if (submit) {
      open.project.jobs[index] = { ...job, status: 'unknown', error: '提交结果待核对，请查询原任务' }
      open = await projects.checkpoint(open)
      try { guard() }
      catch (error) {
        // Nothing was dispatched. Only a previously saved draft can be restored.
        if (direct) open.project.jobs[index] = { ...job, status: 'failed', error: '提交已取消' }
        else open.project.jobs[index] = audio ? project.jobs[index] : job
        await projects.checkpoint(open)
        throw error
      }
    }
    try { await execute(open, job, action, guard) }
    catch {
      job.status = open.project.jobs[index].status
      job.error = '生成操作中断，请核对原任务'
    }
    if (audio && job.status === 'draft') job.input = project.jobs[index].input
    if (direct && job.status === 'draft') job.status = 'failed'
    open.project.jobs[index] = job
    open = await projects.checkpoint(open)
  }
  return open
}
