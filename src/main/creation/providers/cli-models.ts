import type { CreationGuard, VisualModelSpec } from '../../../shared/creation'
import { localRunner } from './cli'
import { falSizes } from './global'
import { ratios, seconds, spec } from './services'

export const seedRange: [number, number] = [0, 2147483647]
const formats = ['png', 'jpeg', 'webp']
const steps = seconds(1, 4).map(String)
const toggle = ['true', 'false']
const wide = [...ratios, '21:9', '3:2', '2:3']
const wanOptions = { prompt_extend: toggle, watermark: toggle }
const wanFields = { seedRange, textOptions: ['negative_prompt'] }
const h3 = { ratios: ['adaptive', ...ratios, '21:9'], durations: seconds(4, 15), resolutions: ['768P', '2K'] }
function mmxImage(h3: boolean, edit = false): Partial<VisualModelSpec> {
  const sizes = h3 ? ['2048x2048', '2720x1536', '1536x2720'] : ['1024x1024', '1920x1080', '1080x1920']
  const ratios = h3 ? ['auto', ...wide] : wide
  const resolutions = h3 ? ['1K', '2K', '4K'] : []
  const conflicts: NonNullable<VisualModelSpec['conflicts']> = []
  for (const size of sizes) {
    for (const ratio of ratios) conflicts.push(['size', size, 'ratio', ratio])
    for (const area of resolutions) conflicts.push(['size', size, 'resolution', area])
  }
  if (!h3) return { sizes, ratios, conflicts, seedRange, options: { n: steps, prompt_optimizer: ['true'] } }
  const options: Record<string, string[]> = { n: seconds(1, 10).map(String), output_format: ['jpg', 'png', 'webp'],
    output_compression: ['0', '50', '75', '85', '95', '100'] }
  for (const level of options.output_compression) conflicts.push(['output_compression', level, 'output_format', 'png'])
  if (!edit) {
    options.prompt_enhance = ['false']
    conflicts.push(['prompt_enhance', 'false', 'ratio', 'auto'])
  }
  return { sizes, ratios, resolutions, options, conflicts }
}
const imageModels = ['3.1', '3.2_fast_m', '3.2_pro_m', '3.2_image_2', '3.2_image_2_5_fast', '3.2_image_2_5_pro',
  '3.2_image_2_6_fast', '3.2_image_2_6_pro']
const videoModels: [string, number, number, string[]][] = [
  ['3.1', 2, 8, ['1080p']], ['3.2', 1, 16, ['1080p']], ['3.0', 5, 5, ['1080p']],
  ['3.2_a', 4, 15, ['480p', '720p', '1080p']], ['3.4', 3, 16, ['540p', '720p', '1080p', '2k', '4k']],
  ['viduq3.1-drama-std', 4, 30, ['480p', '720p', '1080p']], ['viduq2-drama-std', 2, 30, ['480p', '720p', '1080p']]
]
function viduModels() {
  const models: VisualModelSpec[] = []
  for (const version of imageModels) {
    const params = { ratios: [...wide, 'auto', '9:21'], resolutions: ['1080p', '2k', '4k'], options: { sample_count: steps } }
    models.push(spec('vidu', 'text2image:' + version, 'Vidu ' + version + ' · 文生图', 't2i', params),
      spec('vidu', 'reference2image:' + version, 'Vidu ' + version + ' · 参考图', 'i2i', params, 1, 19))
  }
  for (const [version, min, max, resolutions] of videoModels) {
    const wan = version === 'viduq2-drama-std'
    const drama = version === 'viduq3.1-drama-std'
    const params = { durations: seconds(min, max), resolutions, generateAudio: version !== '3.0',
      ratios: drama ? ratios : wan || version === '3.2_a' ? [...ratios, '21:9', 'adaptive'] : wide }
    const name = 'Vidu ' + version
    for (const [type, label, images] of [['text2video', '文生视频', 0], ['img2video', '首帧', 1], ['headtailimg2video', '首尾帧', 2]] as const) {
      if (drama && images || version === '3.4' && images !== 1) continue
      const options: Record<string, string[]> = { codec: ['h264', 'h265', 'h264_pro', 'h265_pro'] }
      if (version === '3.0' && images) options.transition = ['stable', 'creative']
      if (version === '3.2' || version === '3.1' && images) options.transition = ['pro', 'speed']
      if (!drama && !wan) options.schedule_mode = version === '3.2_a' ? ['normal', 'claw_pass']
        : version === '3.4' ? ['normal', 'nopeak'] : ['normal', 'nopeak', 'claw_pass']
      models.push(spec('vidu', type + ':' + version, name + ' · ' + label, images ? 'i2v' : 't2v',
        { ...params, options, ratios: images && !wan ? [] : params.ratios }, images))
    }
  }
  for (const [version, min, max, resolutions] of videoModels) {
    const q4 = version === '3.4'
    const sd = version === '3.2_a'
    const wan = version === 'viduq2-drama-std'
    const drama = version === 'viduq3.1-drama-std'
    const options: Record<string, string[]> = { codec: ['h264', 'h265', 'h264_pro', 'h265_pro'] }
    if (version === '3.2') options.transition = ['pro', 'speed']
    models.push({
      provider: 'vidu', model: 'character2video:' + version, name: 'Vidu ' + version + ' · 多参考', mode: 'm2v',
      ratios: wan || sd ? [...ratios, '21:9', 'adaptive'] : drama ? ratios : wide, resolutions,
      durations: seconds(q4 ? 1 : min, max), generateAudio: version !== '3.0', options,
      references: { min: 1, types: [
        { mediaType: 'image', min: 0, max: q4 ? 15 : sd ? 9 : wan || drama ? 10 : 19 },
        ...(sd || wan || drama || q4 ? [
          { mediaType: 'video', min: 0, max: sd ? 3 : wan ? 5 : 1 },
          { mediaType: 'audio', min: 0, max: sd || q4 ? 3 : wan ? 5 : 10 }
        ] : [])
      ], requireAnyOfTypes: q4 || wan ? undefined : ['image', 'video'] }
    })
  }
  models.push({ provider: 'vidu', model: 'character2video:happywan', name: 'HappyWan · 多参考', mode: 'm2v',
    ratios: [...ratios, '21:9', 'adaptive'], resolutions: ['480p', '720p', '1080p'], durations: seconds(2, 45),
    generateAudio: false, references: { min: 1, types: [
      { mediaType: 'image', min: 0, max: 50 }, { mediaType: 'video', min: 0, max: 10 }, { mediaType: 'audio', min: 0, max: 10 }
    ] } })
  return models
}

export const cliModels: VisualModelSpec[] = [
  ...viduModels(),
  ...['schnell', 'dev'].flatMap(version => [
    spec('fal-cli', 'fal-ai/flux/' + version, 'FLUX ' + version, 't2i', { ratios, seedRange, options: {
      num_images: steps, output_format: formats, num_inference_steps: version === 'schnell' ? steps : ['10', '20', '28', '35', '50'],
      ...(version === 'dev' ? { guidance_scale: ['1', '2', '3.5', '5', '7'] } : {})
    } }),
    spec('replicate-cli', 'black-forest-labs/flux-' + version, 'FLUX ' + version, 't2i', { ratios: [...wide, '4:5', '5:4', '9:21'], seedRange,
      options: { num_outputs: steps, output_format: ['png', 'jpg', 'webp'], output_quality: ['60', '75', '80', '90', '95', '100'],
        megapixels: ['1', '0.25'], go_fast: toggle, num_inference_steps: version === 'schnell' ? steps : ['10', '20', '28', '35', '50'],
        ...(version === 'dev' ? { guidance: ['1', '2', '3.5', '5', '7'] } : {}) } })
  ]),
  spec('minimax-cli', 'image-01', 'MiniMax Image 01', 't2i', mmxImage(false)),
  spec('minimax-cli', 'MiniMax-H3-Image', 'MiniMax H3 · 文生图', 't2i', mmxImage(true)),
  spec('minimax-cli', 'MiniMax-H3-Image-i2i', 'MiniMax H3 · 编辑', 'i2i', mmxImage(true, true), 1, 16),
  spec('minimax-cli', 'MiniMax-Hailuo-2.3', '海螺 2.3 · 文生视频', 't2v', { durations: [6] }),
  spec('minimax-cli', 'MiniMax-Hailuo-2.3-i2v', '海螺 2.3 · 首帧', 'i2v', { durations: [6] }),
  spec('minimax-cli', 'MiniMax-Hailuo-2.3-Fast', '海螺 2.3 Fast · 首帧', 'i2v', { durations: [6] }),
  spec('minimax-cli', 'MiniMax-H3', 'MiniMax H3 · 文生视频', 't2v', h3),
  spec('minimax-cli', 'MiniMax-H3-i2v', 'MiniMax H3 · 首帧', 'i2v', h3),
  spec('minimax-cli', 'MiniMax-H3-frames', 'MiniMax H3 · 首尾帧', 'i2v', h3, 2),
  { provider: 'minimax-cli', model: 'MiniMax-H3-reference', name: 'MiniMax H3 · 多参考', mode: 'm2v', ...h3,
    generateAudio: false, references: { min: 1, requireAnyOfTypes: ['image', 'video'],
      types: ['image', 'audio', 'video'].map(mediaType => ({ mediaType, min: 0 })) } },
  ...['wan2.6-t2i', 'qwen-image-2.0', 'qwen-image-2.0-pro', 'qwen-image-3.0'].map(id =>
    spec('wan-cli', id, id, 't2i', { ratios, ...wanFields, options: { ...wanOptions, n: steps } })),
  spec('wan-cli', 'wan2.7-image', '万相 2.7 · 编辑', 'i2i', { ratios, ...wanFields, options: { ...wanOptions, n: steps } }),
  ...['wan2.6-t2v', 'wan2.6-i2v', 'wan3.0-video', 'wan3.0-video-i2v', 'wan3.0-video-frames'].map(id => {
    const v3 = id.startsWith('wan3')
    const images = id.endsWith('-frames') ? 2 : Number(id.endsWith('-i2v'))
    return spec('wan-cli', id, id, images ? 'i2v' : 't2v', { ...wanFields, options: wanOptions,
      durations: v3 ? seconds(2, 30) : [5, 10, 15], resolutions: v3 ? ['480P', '720P', '1080P'] : ['720P', '1080P'],
      ratios: images ? [] : v3 ? [...ratios, '21:9'] : ['16:9', '9:16'] }, images)
  })
]

interface Parameter { min?: number; max?: number; description_ref?: number; on_invalid?: string; enum?: (string | number)[]; supported?: boolean; max_count?: number; default?: unknown; minimum?: number; maximum?: number }
type Params = Record<string, Parameter>
interface PixMode {
  model_ids: string[]
  model_parameters: Record<string, Params>
  model_rules?: Record<string, { when: { quality?: string; output_format?: string; has_reference_image?: boolean }; parameters: Params }[]>
  variants?: Record<string, { rules: { when: { model: string | { in?: string[]; not_in?: string[] } }; parameters: Params }[] }>
}
interface PixCatalog { capability_domains: { create: { shared_descriptions?: string[]; model_catalog: Record<string, string>; modes: Record<string, PixMode> } } }

export async function pixModels(kind: string, guard: CreationGuard) {
  const run = await localRunner('pixverse')
  guard()
  const { stdout, exitCode } = await run(['capabilities', '--json'])
  if (exitCode !== 0) throw new Error('请更新 PixVerse CLI 后刷新模型')
  const { model_catalog, modes, shared_descriptions } = (JSON.parse(stdout) as PixCatalog).capability_domains.create
  const mode = modes[kind]
  const video = kind === 'video'
  return mode.model_ids.flatMap(id => {
    const fields = Object.fromEntries(Object.entries(mode.model_parameters).map(([key, values]) => [key, values[id]]))
    const max = video ? 1 : fields.images?.max_count ?? 0
    return (max ? [false, true] : [false]).flatMap(ref => {
      const values = { ...fields }
      const rules = mode.model_rules?.[id] ?? []
      for (const rule of rules) if (rule.when.has_reference_image === ref) Object.assign(values, rule.parameters)
      for (const rule of mode.variants?.[(ref ? 'image_to_' : 'text_to_') + kind]?.rules ?? []) {
        const match = rule.when.model
        if (match === id || typeof match === 'object' && (match.in?.includes(id) || match.not_in && !match.not_in.includes(id))) Object.assign(values, rule.parameters)
      }
      const options: Record<string, string[]> = {}
      for (const key of ['background', 'detail_level', 'output_format', 'complexity', 'image_layout', 'multi_shot', 'off_peak', 'raw']) {
        const param = values[key]
        if (!param || param.supported === false) continue
        if (param.enum?.length) options[key] = param.enum.map(String).filter(v => v !== 'gif' && !(ref && v === 'svg'))
        else if (['multi_shot', 'off_peak', 'raw'].includes(key)) options[key] = key === 'off_peak' ? ['true'] : toggle
      }
      if (values.stylize?.supported) options.stylize = ['0', '50', '100', '250', '500', '750', '1000']
      if (values.variety?.supported) options.variety = ['0', '10', '25', '50', '75', '100']
      const seedNote = shared_descriptions?.[values.seed?.description_ref ?? -1]
      const route = spec('pixverse-cli', id + (ref ? ':image' : ''), (model_catalog[id] || id) + (ref ? ' · 参考图' : ''),
        video ? ref ? 'i2v' : 't2v' : ref ? 'i2i' : 't2i', {
          ratios: values.aspect_ratio?.supported === false ? [] : values.aspect_ratio?.enum?.map(String) ?? [],
          resolutions: values.quality?.enum?.map(String), seedRange: values.seed?.supported === false || seedNote?.includes('omitted') ? undefined : seedRange,
          durations: values.duration?.enum?.map(Number).filter(v => v > 0), options,
          generateAudio: video && values.audio?.supported === true && values.audio?.on_invalid !== 'adjust'
        }, Number(ref), ref ? max : 0)
      for (const rule of mode.model_rules?.[id] ?? []) {
        const allowed = rule.parameters.duration?.enum
        if (rule.when.quality && allowed) for (const time of route.durations ?? []) {
          if (!allowed.includes(time)) (route.conflicts ??= []).push(['duration', String(time), 'resolution', rule.when.quality])
        }
      }
      const gif = rules.find(r => r.when.output_format === 'gif' && !r.when.quality)?.parameters
      if (!gif || !values.output_format?.enum?.includes('gif') || !gif.frame_count?.max) return [route]
      const counts = seconds(gif.frame_count.min ?? 2, gif.frame_count.max)
      const animation: VisualModelSpec = { ...route, model: route.model + ':gif', name: route.name + ' · GIF',
        ratios: [], resolutions: gif.quality?.enum?.map(String), options: { frame_count: counts.map(String) } }
      const timing = gif.frame_duration_ms
      if (timing?.supported) animation.options!.frame_duration_ms = [20, 40, 50, 80, 100, 125, 200, 250, 500, 1000, 2000]
        .filter(n => n >= timing.min! && n <= timing.max!).map(String)
      for (const { when, parameters } of rules) {
        if (when.output_format !== 'gif' || !when.quality || !parameters.frame_count?.max) continue
        for (const n of counts) if (n > parameters.frame_count.max) {
          (animation.conflicts ??= []).push(['frame_count', String(n), 'resolution', when.quality])
        }
      }
      return [route, animation]
    })
  })
}

// Keep wire mappings local. The installed CLI can narrow the supported choices for a selected model.
export async function describeCli(route: VisualModelSpec, guard: CreationGuard) {
  const { model, provider } = route
  const fal = provider === 'fal-cli'
  const evo = provider === 'evolink-cli'
  const run = await localRunner(fal ? 'genmedia' : evo ? 'evolink' : 'replicate')
  guard()
  const { stdout, exitCode } = await run(fal ? ['schema', model, '--json'] : [evo ? 'models' : 'model', 'schema', model, '--json'])
  if (exitCode !== 0) throw new Error('读取 CLI 参数失败，请检查版本和登录状态')
  const data = JSON.parse(stdout)
  const schemas = data.components?.schemas
  const fields: Params = fal && Array.isArray(data.input) ? Object.fromEntries(data.input.map((p: Parameter & { name: string }) => [p.name, p]))
    : evo ? data.input_schema?.properties : schemas?.Input?.properties
  if (!fields) return route
  const result = { ...route, options: { ...route.options } }
  const allowed = (key: string, values: string[]) => {
    const field = fields[key]
    const ref = schemas?.[(field as { allOf?: { $ref: string }[] })?.allOf?.[0]?.$ref?.split('/').pop() ?? '']
    const enums = (field?.enum ?? ref?.enum)?.map(String)
    return values.filter(v => (!enums || enums.includes(v)) &&
      (field?.minimum == null || Number(v) >= field.minimum) && (field?.maximum == null || Number(v) <= field.maximum))
  }
  for (const [key, values] of Object.entries(result.options)) {
    if (!evo && !fields[key]) delete result.options[key]
    else result.options[key] = allowed(key, values)
  }
  if (!evo && !fields.seed) delete result.seedRange
  if (fields.seed && result.seedRange) result.seedRange = [fields.seed.minimum ?? result.seedRange[0], fields.seed.maximum ?? result.seedRange[1]]
  if (fal) {
    const sizes = allowed('image_size', Object.values(falSizes))
    result.ratios = fields.image_size ? route.ratios?.filter(v => sizes.includes(falSizes[v])) : []
  } else if (route.ratios && fields.aspect_ratio) result.ratios = allowed('aspect_ratio', route.ratios)
  else if (!evo) result.ratios = []
  if (route.resolutions && fields.resolution) result.resolutions = allowed('resolution', route.resolutions)
  if (route.durations && fields.duration) result.durations = allowed('duration', route.durations.map(String)).map(Number)
  return result
}
