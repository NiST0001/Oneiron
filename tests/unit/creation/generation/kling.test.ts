import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { mediaRoot } from '../fixtures'
import type { GenerationJob, OpenProject } from '../../../../src/shared/creation'
import { klingModels, runKling } from '../../../../src/main/creation/providers/kling'

const guard = () => {}
const reply = (body: unknown) => ({ exitCode: 0, stdout: JSON.stringify({ ok: true, body }) })
const account = reply({ availableModels: {
  text_to_image: [{ model: 'm', arguments: [{ name: 'imageCount', allowedValues: ['1', '4'] }] }],
  text_to_video: [{ model: 'v' }],
  image_to_video: { models: [{ model: 'v', inputs: [{ name: 'first_image' }, { name: 'tail_image' }],
    arguments: [{ name: 'duration', allowedValues: ['5', '10'] }, { name: 'enable_audio' }] }] }
} })

it('keeps Kling routes distinct and only retrieves the submitted generation', async () => {
  const root = await mediaRoot('oneiron-kling-')
  const entry = { id: 'p', file: join(root, '片场.oneironproj'), name: '片场', openedAt: 0 }
  const assets = ['首 图.png', '尾.png'].map(name => ({ id: name, name, kind: 'image' as const, path: name, tags: [], folder: '', updatedAt: 0 }))
  const open: OpenProject = { entry, project: { ...entry, version: 1, revision: 1, updatedAt: 0,
    assets, types: [], entities: [], sequences: [], jobs: [] } }
  const job: GenerationJob = { id: 'j', status: 'draft', createdAt: 0,
    input: { provider: 'kling', kind: 'video', model: 'image_to_video:v', duration: 5, generateAudio: false,
      prompt: '风起\n回头', assetIds: assets.map(a => a.id) } }
  const run = vi.fn(async (args: string[]) => {
    if (args[0] === 'who_am_i') return account
    if (args[0] === 'image_to_video') return reply({ generationId: 'G' })
    if (args[2] === '--output') await writeFile(join(args[3], 'clip.mp4'), 'fixture')
    return reply({ generationId: 'G', status: 'COMPLETED' })
  })
  expect((await klingModels('video', guard, undefined, run)).map(s => s.model)).toEqual(['text_to_video:v', 'image_to_video:v'])
  expect(await klingModels('image', guard, undefined, run)).toMatchObject([{ options: { imageCount: ['1', '4'] } }])
  const sent = await runKling(open, job, 'confirm', guard, run)
  expect(sent).toMatchObject({ status: 'submitted', remote: { taskId: 'G' } })
  expect(run).toHaveBeenLastCalledWith(['image_to_video', '--model', 'v', '--prompt=风起\n回头', '--duration=5', '--enable_audio=false',
    '--image', join(root, '首 图.png'), '--tailImage', join(root, '尾.png')])
  const ready = await runKling(open, { ...job, ...sent }, 'status', guard, run)
  expect(run).toHaveBeenLastCalledWith(['query_tasks', 'G'])
  expect(ready.remote?.ready).toBe('true')
  const result = await runKling(open, { ...job, ...ready }, 'confirm', guard, run)
  expect(result.files).toEqual([expect.stringContaining('clip.mp4')])
  const lost = await runKling(open, { ...job, status: 'unknown' }, 'confirm', guard, run)
  expect(lost.status).toBe('unknown')
  expect(run.mock.calls.filter(([args]) => args[0] === 'image_to_video')).toHaveLength(1)
})
