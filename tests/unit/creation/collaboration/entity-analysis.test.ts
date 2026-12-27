import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { applyEntityEdit, mentions, resolveEntity } from '../../../../src/main/creation/entities'
import { entityAnalysis } from '../../../../src/main/creation/entity-analysis'
import type { TextWrite } from '../../../../src/main/creation/texts'
import type { EntityRef, OpenProject, Track } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

function fixture(): OpenProject {
  return {
    entry: { file: '', id: 'p', name: '工程', openedAt: 0 },
    project: { id: 'p', name: '工程', version: 1, revision: 1, updatedAt: 0,
      entities: [], entityTags: [], types: [], assets: [], sequences: [], jobs: [] }
  }
}

it('按设定行和同名素材归组提取，重复项跳过，对比和一致性检查保留工程', async () => {
  const open = fixture(), { project } = open
  project.assets.push({ id: 'pic', name: '小雨.png', path: 'assets/小雨.png', folder: '', kind: 'image', tags: [], updatedAt: 0 })
  const args = { text: '角色：小雨：黄雨衣\n【场景】森林：晨雾\n普通叙述', assetIds: ['pic'] }
  await entityAnalysis(open, 'entities.extract', args)
  expect(project.entities[0].variants[0]).toMatchObject({ description: '黄雨衣', assetIds: ['pic'], coverId: 'pic' })
  expect(await entityAnalysis(open, 'entities.extract', args)).toMatchObject({ created: [], skipped: ['小雨', '森林'] })
  const ids = project.entities.map(e => e.id)
  project.entities[1].variants.push({ id: 'another', name: '变体 1' })
  const before = structuredClone(project)
  expect(await entityAnalysis(open, 'entities.compare', { ids })).toMatchObject({ differences: ['description', 'coverId', 'assetIds', 'tags'] })
  expect(await entityAnalysis(open, 'entities.consistency', {})).toMatchObject({ duplicateVariants: [{ entityId: ids[1] }], unused: ids })
  expect(project).toEqual(before)
})

it('合并前按各层原选角绑定目标和来源的裸名，节点保持原目标', async () => {
  const open = fixture(), { project } = open
  applyEntityEdit(project, 'entities.save', { entity: { id: 'a', name: '甲', variants: [{ id: 'v', name: '夜' }] } })
  applyEntityEdit(project, 'entities.save', { entity: { id: 'b', name: '乙' } })
  const prompt = '@甲 和 @乙'
  const track: Track = { id: 'track', name: '轨', kind: 'aiVideo', start: 0, duration: 20, clips: [],
    director: { prompt, entities: [{ entityId: 'b' }] },
    shots: [{ id: 's', start: 0, prompt, entities: [{ entityId: 'b' }], fields: { 角色: prompt } }],
    frames: [{ id: 'f', at: 0, prompt, assetId: 'pic', submit: false },
      { id: 'g', at: 1, prompt, assetId: 'pic', submit: false, entities: [{ entityId: 'a', variantId: 'v' }, { entityId: 'b' }] }] }
  const audio: Track = { id: 'audio', name: '配音', kind: 'aiAudio', mode: 'tts', start: 0, duration: 20, clips: [],
    director: { prompt: '', entities: [{ entityId: 'a', variantId: 'v' }] },
    cues: [{ id: 'c', at: 0, text: prompt, entity: { entityId: 'b' } }] }
  project.sequences.push({ id: 'v', name: '片', width: 10, height: 10, fps: 24, fpsDen: 1, sampleRate: 44100, updatedAt: 0, tracks: [track, audio] })
  project.nodes = [{ id: 'node', kind: 'image', x: 0, y: 0, prompt, inputs: [], settings: { provider: 'local' } }]
  await entityAnalysis(open, 'entities.merge', { targetId: 'a', sourceIds: ['b'] })
  const refs = (prompt: string, entities?: EntityRef[], ...parents: (EntityRef[] | undefined)[]) => {
    const result: EntityRef[] = []
    mentions(project, { prompt, entities, parents }, ref => result.push(ref))
    return result
  }
  const pair = [{ entityId: 'a' }, { entityId: 'a', variantId: project.entities[0].variants[1].id }]
  const director = track.director!, shot = track.shots![0], [frame, local] = track.frames!, cue = audio.cues![0]
  expect(refs(director.prompt, director.entities)).toEqual(pair)
  expect(refs(shot.prompt, shot.entities, director.entities)).toEqual(pair)
  expect(refs(shot.fields!.角色, shot.entities, director.entities)).toEqual(pair)
  expect(refs(frame.prompt, frame.entities, shot.entities, director.entities)).toEqual(pair)
  expect(refs(local.prompt, local.entities, shot.entities, director.entities)).toEqual([{ entityId: 'a', variantId: 'v' }, pair[1]])
  expect(refs(cue.text, [cue.entity!])).toEqual(pair)
  expect(refs(project.nodes[0].prompt)).toEqual(pair)
})

it('合并保留展示设定、隐藏镜头和台词引用，文本沿原事务改写，任务快照保留', async () => {
  const open = fixture(), { project } = open
  const root = await mediaRoot('oneiron-merge-')
  open.entry.file = join(root, 'project.oneironproj')
  await mkdir(join(root, 'assets'))
  await writeFile(join(root, 'assets', 'story.md'), '角色：阿青：夜行\r\n@阿青·夜 和 @〔旧名#old/day〕')
  project.assets.push({ id: 't', name: 'story.md', path: 'assets/story.md', folder: '', kind: 'text', tags: [], updatedAt: 0 })
  applyEntityEdit(project, 'entities.save', { entity: { id: 'new', name: '新青', description: '基础' } })
  applyEntityEdit(project, 'entities.save', { entity: { id: 'old', name: '阿青', variantMode: 'only', displayVariantId: 'night',
    variants: [{ id: 'day', name: '昼' }, { id: 'night', name: '夜', description: '夜行' }] } })
  const track: Track = { id: 'track', name: '轨', kind: 'aiVideo', start: 0, duration: 20, clips: [],
    director: { prompt: '@阿青', entities: [{ entityId: 'old' }] },
    headTrim: { shots: [{ id: 's', start: 0, prompt: '@阿青', entities: [{ entityId: 'old', variantId: 'day' }] }] },
    cues: [{ id: 'c', at: 1, text: '你好', entity: { entityId: 'old' } }] }
  project.sequences.push({ id: 'v', name: '片', width: 10, height: 10, fps: 24, fpsDen: 1, sampleRate: 44100, updatedAt: 0, tracks: [track] })
  project.jobs.push({ id: 'j', createdAt: 1, status: 'done', input: { kind: 'image', provider: 'local', prompt: '', assetIds: [], entities: [{ entityId: 'old' }] } })
  const texts: TextWrite[] = []
  await entityAnalysis(open, 'entities.merge', { targetId: 'new', sourceIds: ['old'] }, [], texts)
  const [day, night] = project.entities[0].variants
  expect(project.entities).toHaveLength(1)
  expect(resolveEntity(project, { entityId: 'new' }).description).toBe('基础')
  expect(track.director!.entities).toEqual([{ entityId: 'new', variantId: night.id }])
  expect(track.cues![0].entity).toEqual(track.director!.entities![0])
  expect(track.headTrim!.shots![0].prompt).toContain(`#new/${day.id}`)
  expect(texts[0].after).toContain('\r\n')
  expect(mentions(project, { prompt: texts[0].after! }, () => {})).toContain('新青·夜 和 新青·昼')
  expect(project.jobs[0].input.entities).toEqual([{ entityId: 'old' }])
})
