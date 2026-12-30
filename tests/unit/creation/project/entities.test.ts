import { expect, it } from 'vitest'
import { applyEntityEdit, builtinTypes, resolveEntity, resolveGenerationInput } from '../../../../src/main/creation/entities'
import type { Asset, CreationProject, GenerationInput } from '../../../../src/shared/creation'

const asset = (id: string, kind: Asset['kind'] = 'image'): Asset => ({
  id, kind, name: id, path: `assets/${id}`, updatedAt: 1, tags: [], folder: ''
})
function project(): CreationProject {
  return {
    version: 1, id: 'project', name: '短片', revision: 1, updatedAt: 1, types: builtinTypes(),
    assets: [asset('portrait'), asset('winter'), asset('views'), asset('voice', 'audio'), asset('motion', 'video')],
    entities: [], sequences: [], jobs: []
  }
}
const actor = {
  id: 'actor', typeId: 'character', name: '小林', description: '常服', voice: '轻快', coverId: 'portrait',
  values: { 年龄: 20, 外貌: '短发', 三视图: 'views', 声音样本: 'voice' }, assetIds: ['portrait', 'motion'],
  variants: [{ id: 'coat', name: '冬装', description: '白色大衣', voice: '沉稳', values: { 年龄: 30 },
    assetIds: ['winter', 'voice'], coverId: 'winter' }]
}
const coat = { entityId: 'actor', variantId: 'coat' }
const image: GenerationInput = { kind: 'image', provider: 'jimeng-novel', prompt: '让@小林·冬装穿过雪地，跟拍@小林·冬装。', assetIds: [] }

it('当前实体的自定义字段独立保存，变体继承或覆盖，生成只取名称、描述和参考图', () => {
  const p = project()
  const customFields = [{ name: '阵营', kind: 'text' }, { name: '级别', kind: 'number' }]
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, customFields, values: { 阵营: '北境', 级别: 1 },
    variants: [{ ...actor.variants[0], values: { 级别: 2 } }] } })
  expect(resolveEntity(p, coat).values).toEqual({ 阵营: '北境', 级别: 2 })
  const result = resolveGenerationInput(p, image)
  expect(result.prompt).toBe('小林\n描述：白色大衣\n外观参考：参考图 1\n\n让小林穿过雪地，跟拍小林。')
  expect(p.types).toEqual(builtinTypes())
  expect(() => applyEntityEdit(p, 'entities.save', { entity: { ...actor, id: 'other', values: { 阵营: '南' } } })).toThrow('没有字段')
  expect(() => applyEntityEdit(p, 'entities.save', { entity: { ...actor, customFields: [{ name: '年龄', kind: 'text' }] } })).toThrow('字段重名')
})

it('keeps tags, custom media, notes and entity videos local while retaining explicit manual videos', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, tags: ['内部标签'],
    description: '常服@【动作#motion】', customFields: [{ name: '内部图片', kind: 'image' }, { name: '备注', kind: 'longText' }],
    values: { 内部图片: 'views', 备注: '@【冬季#winter】' }, assetIds: ['motion', 'voice'] } })
  const video: GenerationInput = { provider: 'evolink', kind: 'video', prompt: '@小林挥手', assetIds: [] }
  const result = resolveGenerationInput(p, video)
  expect(result.assetIds).toEqual(['portrait', 'voice'])
  expect(result.prompt).toBe('小林\n描述：常服\n外观参考：@image1；音色参考：@audio1\n\n小林挥手')
  expect(resolveGenerationInput(p, { ...video, assetIds: ['motion'] }).assetIds).toEqual(['motion', 'portrait', 'voice'])
})

it('keeps directory links on rename and binds picker tokens to the chosen look despite a namesake', () => {
  const p = project()
  const links = ['image', 'canvas:default']
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, links } })
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, name: '林夏' } })
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, id: 'other' } })
  expect(p.entities[0].links).toEqual(links)
  const input = resolveGenerationInput(p, { ...image, prompt: '让@〔小林·冬装#actor/coat〕出门' })
  expect(input.entities).toEqual([coat])
  expect(input.prompt).toContain('让林夏出门')
  expect(input.prompt).not.toContain('actor')
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, links: [] } })
  expect(p.entities[0].links).toBeUndefined()
})

it('binds each character to numbered originals alongside manual inputs and reserves the animatic slot', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: actor })
  const video: GenerationInput = { provider: 'evolink', kind: 'video', prompt: '@小林 与 @小林·冬装', assetIds: ['views'] }
  const result = resolveGenerationInput(p, video)
  expect(result.assetIds).toEqual(['views', 'portrait', 'voice', 'winter'])
  expect(result.prompt).toContain('小林\n描述：常服')
  expect(result.prompt).toContain('外观参考：@image2；外观参考：@image1；音色参考：@audio1')
  expect(result.prompt).toContain('外观参考：@image3；音色参考：@audio1；外观参考：@image1')
  expect(resolveGenerationInput(p, { ...video, mode: 'animatic' }).prompt).not.toMatch(/@video|沉稳|冬装|年龄/)
})

it('keeps editable project-local templates, generated IDs and per-field variant inheritance', () => {
  const p = project()
  p.types[0].fields.length = 0
  expect(project().types[0].fields.length).toBeGreaterThan(0)
  const fields = [{ name: '天气', kind: 'choice', options: ['雪', '晴'] }, { name: '温度', kind: 'number' }]
  applyEntityEdit(p, 'types.save', { type: { name: '气候', fields } })
  const type = p.types.at(-1)!
  expect(type.id).toBeTruthy()
  applyEntityEdit(p, 'entities.save', { entity: { name: '清晨', typeId: type.id,
    values: { 天气: '雪', 温度: 0 }, variants: [{ name: '午后', values: { 天气: '晴' } }] } })
  const [entity] = p.entities
  const ref = { entityId: entity.id, variantId: entity.variants[0].id }
  expect(ref.entityId).toBeTruthy()
  expect(ref.variantId).toBeTruthy()
  applyEntityEdit(p, 'entities.save', { entity: { ...entity, name: '山谷' } })
  expect(resolveEntity(p, ref)).toEqual({ name: '山谷·午后', values: { 天气: '晴', 温度: 0 }, description: '', assetIds: [] })
  expect(() => applyEntityEdit(p, 'types.save', { type: { ...type, fields: [fields[1]] } })).toThrow('天气')
  expect(() => applyEntityEdit(p, 'entities.save', { entity: { ...entity, values: { 天气: '雨' } } })).toThrow('选项')
  expect(p.entities).toHaveLength(1)
  expect(resolveEntity(p, { entityId: entity.id }).values).toEqual({ 天气: '雪', 温度: 0 })
})

it('expands exact variant references once, freezes the result and respects manually selected media and voice', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: actor })
  const auto = resolveGenerationInput(p, image)
  expect(auto).toMatchObject({ entities: [coat], assetIds: ['winter', 'views'] })
  expect(auto.prompt).toContain('让小林穿过雪地')
  expect(auto.prompt.match(/白色大衣/g)).toHaveLength(1)
  expect(auto.prompt).not.toMatch(/年龄|外貌|冬装|沉稳/)
  expect(auto.voice).toBeUndefined()
  expect(auto.prompt).not.toMatch(/常服|声音样本|views|voice/)
  expect(resolveGenerationInput(p, auto)).toEqual(auto)
  const manual = resolveGenerationInput(p, { ...image, assetIds: ['views', 'views'], voice: '旁白', entities: [coat] })
  expect(manual).toMatchObject({ entities: [coat], voice: '旁白', assetIds: ['views', 'winter'] })
  const look = resolveEntity(p, coat)
  look.values.外貌 = '更改'
  look.assetIds.pop()
  expect(resolveEntity(p, coat)).toMatchObject({ values: { 外貌: '短发' }, assetIds: ['winter', 'voice'] })
  applyEntityEdit(p, 'entities.remove', { id: actor.id })
  expect(auto.prompt).toContain('白色大衣')
  expect(image.assetIds).toEqual([])
})

it('matches the longest name, uses explicit IDs for duplicate names and keeps narration free of stage directions', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: actor })
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, id: 'other', voice: '另一人' } })
  applyEntityEdit(p, 'entities.save', { entity: { typeId: 'prop', name: '小林的伞', id: 'umbrella' } })
  expect(() => resolveGenerationInput(p, image)).toThrow('重名')
  expect(resolveGenerationInput(p, { ...image, entities: [coat] }).entities).toEqual([coat])
  expect(resolveGenerationInput(p, { ...image, prompt: '@小林', entities: [coat] })).toMatchObject({
    entities: [coat], assetIds: ['winter', 'views']
  })
  expect(resolveGenerationInput(p, { ...image, prompt: '@小林的伞，mail@example.org' }).entities).toEqual([{ entityId: 'umbrella' }])
  expect(resolveGenerationInput(p, { kind: 'audio', provider: 'dreamina', mode: 'tts', entities: [coat],
    prompt: '@小林·冬装 下雪了。', assetIds: [] })).toMatchObject({ prompt: '下雪了。', voice: '沉稳', assetIds: [] })
})

it('保存实体清理基础和变体的失效引用，保留有效引用和普通文字', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: { ...actor, coverId: 'gone', assetIds: ['portrait','gone','motion'],
    customFields: [{ name: '照片', kind: 'image' }], values: { 三视图: 'gone', 声音样本: 'voice', 服装: 'gone' },
    variants: [{ id: 'coat', name: '冬装', coverId: 'winter', assetIds: ['gone'], values: { 照片: 'gone' } }] } })
  const [saved] = p.entities
  expect(saved.coverId).toBeUndefined()
  expect(saved.assetIds).toEqual(['portrait', 'motion'])
  expect(saved.values).toEqual({ 声音样本: 'voice', 服装: 'gone' })
  expect(saved.variants[0]).toMatchObject({ coverId: 'winter', assetIds: [], values: {} })
})

it('rejects missing, mistyped and orphaned references without changing the draft on failure', () => {
  const p = project()
  applyEntityEdit(p, 'entities.save', { entity: actor })
  for (const patch of [{ coverId: 'voice' }, { values: { 三视图: 'motion' } },
    { typeId: 'gone' }, { variants: [actor.variants[0], actor.variants[0]] }]) {
    expect(() => applyEntityEdit(p, 'entities.save', { entity: { ...actor, ...patch } })).toThrow()
  }
  expect(() => resolveEntity(p, { ...coat, variantId: 'missing' })).toThrow('变体')
  expect(() => resolveGenerationInput(p, { ...image, prompt: '@小林·夏装' })).toThrow('变体')
  expect(() => resolveGenerationInput(p, { ...image, assetIds: ['absent'] })).toThrow('素材')
  expect(() => resolveGenerationInput(p, { ...image, assetIds: ['voice'] })).toThrow('类型')
  p.sequences.push({ id: 'seq', name: '雪景', fps: 25, fpsDen: 1, width: 800, height: 600, sampleRate: 48000, updatedAt: 1,
    tracks: [{ id: 'line', name: '对白', kind: 'aiAudio', clips: [], start: 0, duration: 25,
      cues: [{ id: 'cue', at: 0, text: '下雪了。', entity: coat }] }] })
  expect(() => applyEntityEdit(p, 'entities.remove', { id: actor.id })).toThrow('对白')
  expect(() => applyEntityEdit(p, 'entities.save', { entity: { ...actor, variants: [] } })).toThrow('对白')
  expect(resolveEntity(p, coat).description).toBe('白色大衣')
})
