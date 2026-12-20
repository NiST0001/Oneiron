import type { Asset, CreationGuard, GenerationInput, GenerationJob, OpenProject, VisualModelSpec, VisualProvider } from '../../../shared/creation'
import { jimengCapabilities, jimengModels, runJimeng } from './jimeng'
import { klingCapabilities, klingModels, prepareKling, runKling } from './kling'
import { evoModels, resolveEvoModel } from './evolink/catalog'
import { runEvoLink } from './evolink'
import type { Result } from './mapping'
import { checkOptions } from './options'
import { globalModels, vidu, fal, runway, replicate } from './global'
import { chinaModels, minimax, wan, pixverse } from './china'
import { comfyModels, comfyui } from './comfyui'
import { executeService, keys, Request, validate } from './services'
import { localProgram } from '../programs'
import { cliModels, describeCli, pixModels } from './cli-models'

import { bailian, binaries, evoCli, genmedia, mmx, pixverseCli, replicateCli } from './commands'

const services = { vidu, fal, runway, replicate, minimax, wan, pixverse, comfyui,
  'minimax-cli': mmx, 'wan-cli': bailian, 'pixverse-cli': pixverseCli, 'fal-cli': genmedia,
  'replicate-cli': replicateCli, 'evolink-cli': evoCli, 'comfyui-cli': comfyui }
const catalog = [...globalModels, ...chinaModels, ...cliModels]

export function isVisualProvider(value: unknown): value is VisualProvider {
  return value === 'jimeng-novel' || value === 'kling' || value === 'evolink' || typeof value === 'string' && Object.hasOwn(services, value)
}

// Request options only. This route never instantiates a model runtime or reads an account.
export async function providerCapabilities() {
  return {
    ...Object.fromEntries(await Promise.all(Object.entries(binaries).map(async ([name, binary]) =>
      [name, { binary, available: Boolean(await localProgram(binary)) }]))),
    ...Object.fromEntries(Object.entries(keys).map(([name, variable]) => [name, { configured: !!process.env[variable]?.trim(), variable }])),
    vidu: { configured: !!process.env.VIDU_TOKEN?.trim(), variable: keys.vidu, available: Boolean(await localProgram('vidu-cli')) },
    comfyui: { configured: !!process.env.ONEIRON_COMFYUI_DIR, variable: 'ONEIRON_COMFYUI_DIR' },
    'jimeng-novel': await jimengCapabilities(),
    kling: await klingCapabilities(),
    evolink: { configured: !!process.env.EVOLINK_API_KEY?.trim(), models: evoModels }
  }
}

export async function providerModels(provider: unknown, kind: unknown, guard: CreationGuard, model?: unknown) {
  if (kind !== 'image' && kind !== 'video') throw new Error('请选择图像或视频')
  if (provider === 'kling') return { provider, kind, models: await klingModels(kind, guard, typeof model === 'string' ? model : undefined) }
  if (provider === 'pixverse-cli') {
    const models = await pixModels(kind, guard)
    return { provider, kind, models: models.filter(s => !model || s.model === model) }
  }
  if (provider === 'evolink-cli' || provider === 'fal-cli' || provider === 'replicate-cli') {
    const models: VisualModelSpec[] = provider === 'evolink-cli'
      ? evoModels[kind].filter(s => !model || s.model === model).map(s => ({ ...s, provider }))
      : cliModels.filter(s => s.provider === provider && kind === 'image' && (!model || s.model === model))
    if (model && models.length) return { provider, kind, models: [await describeCli(models[0], guard)] }
    return { provider, kind, models }
  }
  if (provider === 'evolink') return { provider, kind, models: evoModels[kind] }
  if (provider === 'jimeng-novel' || provider == null) {
    return { provider: 'jimeng-novel', kind, models: await jimengModels(kind, guard, undefined, typeof model === 'string' ? model : undefined) }
  }
  if (provider === 'comfyui' || provider === 'comfyui-cli') return { provider, kind, models: await comfyModels(kind, typeof model === 'string' ? model : undefined, provider) }
  if (isVisualProvider(provider)) return { provider, kind, models: catalog.filter(s => s.provider === provider
    && s.mode.endsWith(kind === 'image' ? '2i' : '2v') && (!model || s.model === model)) }
  throw new Error('请选择生成服务')
}

export function prepareVisual(input: GenerationInput, assets: Asset[], selected?: VisualModelSpec) {
  const { kind, provider, model, duration, mode, seed, generateAudio, effort } = input
  if (kind !== 'image' && kind !== 'video' || !isVisualProvider(provider)) {
    throw new Error('请选择图像或视频生成服务')
  }
  if (!model?.trim()) throw new Error('请先选择或填写生成模型')
  if (provider === 'jimeng-novel' && (input.size || input.quality || Object.keys(input.options ?? {}).length)) {
    throw new Error('即梦请使用当前模型的画面比例和分辨率')
  }
  if (kind === 'image' && (duration != null || generateAudio != null || mode && mode !== 'references')) {
    throw new Error('图像任务请移除视频参数')
  }
  if (kind === 'video') {
    if (mode && mode !== 'references' && mode !== 'animatic') throw new Error('请选择多素材参考或预演视频参考')
    if (mode === 'animatic' && assets[0]?.kind !== 'video') throw new Error('预演视频须作为首项参考素材')
    if (duration != null && (!Number.isInteger(duration) || duration <= 0)) throw new Error('请将视频时长调整为整数秒')
    if (generateAudio != null && typeof generateAudio !== 'boolean') throw new Error('同步音频请使用开关值')
  }
  if (provider === 'jimeng-novel' && seed != null && (kind !== 'video' || !Number.isSafeInteger(seed))) throw new Error('即梦视频的随机种子请填整数')
  if (effort && (provider !== 'jimeng-novel' || kind !== 'image')) throw new Error('推理档位仅用于即梦图像')
  if (provider === 'jimeng-novel' && selected?.provider === provider && selected.model === model && selected.mode === kind) {
    checkOptions(input, selected, assets)
  }
  const localCatalog = provider === 'comfyui' || provider === 'comfyui-cli' || provider === 'pixverse-cli'
  if (localCatalog && selected) return validate(input, assets, selected)
  if (selected && (provider === 'fal-cli' || provider === 'replicate-cli')) validate(input, assets, selected)
  if (!localCatalog && provider !== 'evolink-cli' && Object.hasOwn(services, provider)) {
    return validate(input, assets, catalog.find(s => s.provider === provider && s.model === model))
  }
  if (provider === 'kling') return prepareKling(input, assets, selected)
  if (provider === 'evolink' || provider === 'evolink-cli') {
    const route = resolveEvoModel(input, assets)
    if (kind === 'video') return route.mode === 'video' ? (assets.length ? 'i2v' : 't2v') : route.mode
  }
  return kind === 'image' ? (assets.length ? 'i2i' : 't2i') : (assets.length ? 'm2v' : 't2v')
}

export function runVisual(open: OpenProject, job: GenerationJob, action: 'confirm' | 'status', guard: CreationGuard): Promise<Result> {
  if (job.input.provider === 'jimeng-novel') return runJimeng(open, job, action, guard)
  if (job.input.provider === 'kling') return runKling(open, job, action, guard)
  if (job.input.provider === 'evolink') return runEvoLink(open, job, action, guard)
  const provider = job.input.provider
  if (!isVisualProvider(provider)) throw new Error('请选择生成服务')
  const request = new Request(open, job, action, guard)
  if (request.submit) prepareVisual(job.input, request.assets)
  return executeService(services[provider], request)
}
