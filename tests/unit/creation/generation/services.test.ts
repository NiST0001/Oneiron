import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import type { GenerationJob, OpenProject, VisualProvider } from '../../../../src/shared/creation'
import { prepareVisual, providerModels, runVisual } from '../../../../src/main/creation/providers'
import { keys } from '../../../../src/main/creation/providers/services'
import { runGeneration } from '../../../../src/main/creation/generation'
import type { CreationProjects } from '../../../../src/main/creation/projects'
import { hasMediaTools, media, mediaRoot } from '../fixtures'

const cli = vi.hoisted(() => vi.fn())
vi.mock('../../../../src/main/creation/providers/cli', async original => ({
  ...await original<typeof import('../../../../src/main/creation/providers/cli')>(), localRunner: async () => cli
}))
const guard = () => {}
const fetchMock = vi.fn<typeof fetch>()
afterEach(() => { vi.unstubAllGlobals(); vi.unstubAllEnvs(); vi.resetAllMocks() })
async function fixture() {
  const root = await mediaRoot('oneiron-services-')
  const entry = { id: 'p', file: join(root, 'p.oneironproj'), name: 'p', openedAt: 0 }
  const open: OpenProject = { entry, project: { ...entry, version: 1, revision: 1, updatedAt: 0,
    assets: [], types: [], entities: [], sequences: [], jobs: [] } }
  vi.stubGlobal('fetch', fetchMock)
  for (const name of Object.values(keys)) vi.stubEnv(name, 'fixture-secret')
  return { open, root }
}
function draft(provider: VisualProvider, model: string, kind: 'image' | 'video'): GenerationJob {
  return { id: 'j', status: 'draft', createdAt: 0, input: { provider, model, kind, prompt: '山雨', assetIds: [] } }
}
const samples = [
  ['runway', 'video', { id: '123' }, { status: 'SUCCEEDED', output: ['https://example.org/video.mp4'] }],
  ['replicate', 'image', { id: '123' }, { status: 'succeeded', output: ['https://example.org/image.png'] }],
  ['fal', 'image', { request_id: '123' }, { status: 'COMPLETED' }],
  ['minimax', 'video', { task_id: '123' }, { status: 'Success', file_id: 'abc' }],
  ['wan', 'video', { output: { task_id: '123' } }, { output: { task_status: 'SUCCEEDED', video_url: 'https://example.org/video.mp4' } }],
  ['pixverse', 'video', { ErrCode: 0, Resp: { video_id: 123 } }, { ErrCode: 0, Resp: { status: 1, url: 'https://example.org/video.mp4' } }]
] as const
it.each(samples)('%s submits once and polls by original ID', async (provider, kind, sent, done) => {
  const { open } = await fixture()
  const { models } = await providerModels(provider, kind, guard)
  const job = draft(provider, models[0].model, kind)
  expect(prepareVisual(job.input, [])).toBe(kind === 'image' ? 't2i' : 't2v')
  fetchMock.mockResolvedValueOnce(Response.json(sent)).mockResolvedValueOnce(Response.json(done))
  const submitted = await runVisual(open, job, 'confirm', guard)
  expect(submitted.remote?.taskId).toBe('123')
  const ready = await runVisual(open, { ...job, ...submitted }, 'status', guard)
  expect(ready.remote?.ready).toBe('true')
  expect(JSON.stringify(ready)).not.toContain('fixture-secret')
  expect(fetchMock.mock.calls[1][0]).toContain('123')
  expect(fetchMock.mock.calls[1][1]?.method).not.toBe('POST')
  expect(fetchMock).toHaveBeenCalledTimes(2)
})

it.each([
  ['fal-cli', 'fal-ai/flux/dev', { guidance_scale: '3.5' }, ['--guidance_scale', '3.5', '--seed', '0']],
  ['replicate-cli', 'black-forest-labs/flux-dev', { output_format: 'webp' }, ['output_format=webp', 'seed=0']],
] as const)('maps %s selected arguments including seed zero', async (provider, model, options, flags) => {
  const { open } = await fixture()
  const job = draft(provider, model, 'image')
  Object.assign(job.input, { options, seed: 0 })
  expect(prepareVisual(job.input, [])).toBe('t2i')
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: '{"request_id":"a","id":"a"}' })
  await runVisual(open, job, 'confirm', guard)
  expect(cli.mock.calls[0][0]).toEqual(expect.arrayContaining([...flags]))
  expect(() => prepareVisual({ ...job.input, seed: -1 }, [])).toThrow()
})

it('keeps H3 controls separate from Hailuo and maps Vidu audio and transition', async () => {
  const { open } = await fixture()
  const job = draft('minimax-cli', 'MiniMax-H3', 'video')
  Object.assign(job.input, { duration: 12, resolution: '2K', ratio: '16:9' })
  expect(prepareVisual(job.input, [])).toBe('t2v')
  expect(() => prepareVisual({ ...job.input, model: 'MiniMax-Hailuo-2.3' }, [])).toThrow()
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: '{"taskId":"a"}' })
  await runVisual(open, job, 'confirm', guard)
  expect(cli.mock.calls[0][0]).toEqual(expect.arrayContaining(['--duration', '12', '--resolution', '2K']))
  const v = draft('vidu', 'text2video:3.2', 'video')
  Object.assign(v.input, { generateAudio: false, options: { transition: 'speed' } })
  expect(prepareVisual(v.input, [])).toBe('t2v')
  vi.stubEnv('VIDU_TOKEN', 'test')
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: '{"id":"a"}' })
  await runVisual(open, v, 'confirm', guard)
  expect(cli.mock.calls[1][0]).toEqual(expect.arrayContaining(['--with-audio=false', '--transition', 'speed']))
})

it('filters PixVerse fixed audio, ignored seed and reference framing from the installed catalog', async () => {
  const capabilities = { shared_descriptions: ['Accepted silently but omitted from the request.'], model_catalog: {}, modes: {
    video: { model_ids: ['v7'], model_parameters: { aspect_ratio: { v7: { enum: ['16:9'] } },
      audio: { v7: { supported: true, on_invalid: 'adjust' } } },
      variants: { image_to_video: { rules: [{ when: { model: 'v7' }, parameters: { aspect_ratio: { supported: false } } }] } } },
    image: { model_ids: ['image'], model_parameters: { seed: { image: { description_ref: 0 } } } }
  } }
  const reply = { exitCode: 0, stdout: JSON.stringify({ capability_domains: { create: capabilities } }) }
  cli.mockResolvedValueOnce(reply).mockResolvedValueOnce(reply)
  const video = await providerModels('pixverse-cli', 'video', guard)
  expect(video.models[0]).toMatchObject({ generateAudio: false, ratios: ['16:9'] })
  expect(video.models[1]).toMatchObject({ mode: 'i2v', ratios: [] })
  const image = await providerModels('pixverse-cli', 'image', guard)
  expect(image.models[0].seedRange).toBeUndefined()
})

it('narrows FLUX options by CLI schema without mutating the shared catalog', async () => {
  const model = 'fal-ai/flux/dev'
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: JSON.stringify({ input: [{ name: 'output_format', enum: ['jpeg'] }] }) })
  const { models } = await providerModels('fal-cli', 'image', guard, model)
  expect(models[0].options).toEqual({ output_format: ['jpeg'] })
  expect(models[0].ratios).toEqual([])
  const job = draft('fal-cli', model, 'image')
  expect(() => prepareVisual({ ...job.input, seed: 0 }, [], models[0])).toThrow()
  expect(() => prepareVisual({ ...job.input, options: { output_format: 'png' } }, [], models[0])).toThrow()
  expect((await providerModels('fal-cli', 'image', guard)).models.find(m => m.model === model)?.options?.output_format).toContain('png')
})

it('maps H3 dimensions, enhancement and compression through mmx and keeps them off image-01', async () => {
  const { open } = await fixture()
  const job = draft('minimax-cli', 'MiniMax-H3-Image', 'image')
  Object.assign(job.input, { size: '2720x1536', options: { prompt_enhance: 'false', output_compression: '85' } })
  expect(prepareVisual(job.input, [])).toBe('t2i')
  expect(() => prepareVisual({ ...job.input, resolution: '2K' }, [])).toThrow()
  expect(() => prepareVisual({ ...job.input, model: 'image-01' }, [])).toThrow()
  cli.mockResolvedValueOnce({ exitCode: 1, stdout: '' })
  await runVisual(open, job, 'confirm', guard)
  expect(cli.mock.calls[0][0]).toEqual(expect.arrayContaining(['--size', '2720x1536', '--no-prompt-enhance', '--output-compression', '85']))
})

it('sends a negative prompt only with the Bailian CLI', async () => {
  const { open } = await fixture()
  const job = draft('wan-cli', 'wan2.6-t2v', 'video')
  job.input.options = { negative_prompt: '文字、水印' }
  expect(prepareVisual(job.input, [])).toBe('t2v')
  expect(() => prepareVisual({ ...job.input, provider: 'wan' }, [])).toThrow()
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: '{"task_id":"wan"}' })
  await runVisual(open, job, 'confirm', guard)
  expect(cli.mock.calls[0][0]).toContain('--negative-prompt=文字、水印')
})

it('uses only GIF dimensions and frame limits advertised by PixVerse', async () => {
  const { open } = await fixture()
  const image = { model_ids: ['i'], model_parameters: { output_format: { i: { enum: ['gif', 'png'] } } },
    model_rules: { i: [
      { when: { output_format: 'gif' }, parameters: { quality: { enum: ['512x512', '960x960'] },
        frame_count: { min: 2, max: 16 }, frame_duration_ms: { supported: true, min: 20, max: 2000 } } },
      { when: { output_format: 'gif', quality: '960x960' }, parameters: { frame_count: { max: 9 } } }
    ] } }
  const result = { exitCode: 0, stdout: JSON.stringify({ capability_domains: { create: { model_catalog: {}, modes: { image } } } }) }
  cli.mockResolvedValueOnce(result).mockResolvedValueOnce(result).mockResolvedValueOnce({ exitCode: 0, stdout: '{"image_id":"42"}' })
  const { models } = await providerModels('pixverse-cli', 'image', guard)
  const job = draft('pixverse-cli', 'i:gif', 'image')
  Object.assign(job.input, { resolution: '512x512', options: { frame_count: '12', frame_duration_ms: '125' } })
  expect(prepareVisual(job.input, [], models[1])).toBe('t2i')
  expect(() => prepareVisual({ ...job.input, resolution: '960x960' }, [], models[1])).toThrow()
  expect((await runVisual(open, job, 'confirm', guard)).remote?.taskId).toBe('42')
  expect(cli.mock.calls[2][0]).toEqual(expect.arrayContaining(['--model', 'i', '--output-format', 'gif', '--frame-count', '12', '--frame-duration-ms', '125']))
})

const commands = [
  ['minimax-cli', 'video', 'MiniMax-Hailuo-2.3', { taskId: '123' }, { status: 'Success', file_id: '42' }, 'generate'],
  ['wan-cli', 'video', 'wan2.6-t2v', { task_id: '123' }, { task_status: 'SUCCEEDED', video_url: 'https://example.org/v.mp4' }, 'generate'],
  ['pixverse-cli', 'video', 'v6', { video_id: '123' }, { status_code: 1 }, 'create'],
  ['fal-cli', 'image', 'fal-ai/flux/schnell', { request_id: '123' }, { status: 'COMPLETED' }, 'run'],
  ['replicate-cli', 'image', 'black-forest-labs/flux-schnell', { id: '123' }, { status: 'succeeded', output: ['https://example.org/i.png'] }, 'run'],
  ['evolink-cli', 'image', 'gpt-image-1.5', { task_id: '123' }, { status: 'completed', results: [{ url: 'https://example.org/i.png' }] }, 'generate']
] as const
it.each(commands)('%s retains the CLI task across polls and lost receipts', async (provider, kind, model, sent, done, verb) => {
  const { open } = await fixture()
  const catalog = () => {
    if (provider === 'pixverse-cli') cli.mockResolvedValueOnce({ exitCode: 0, stdout: JSON.stringify({
      capability_domains: { create: { model_catalog: { v6: 'PixVerse V6' }, modes: { video: { model_ids: ['v6'], model_parameters: {} } } } }
    }) })
  }
  catalog()
  const { models } = await providerModels(provider, kind, guard)
  cli.mockClear()
  expect(models).toContainEqual(expect.objectContaining({ provider, model }))
  const job = draft(provider, model, kind)
  catalog()
  cli.mockResolvedValueOnce({ exitCode: 0, stdout: JSON.stringify(sent) })
    .mockResolvedValueOnce({ exitCode: 0, stdout: JSON.stringify(done) })
  catalog()
  cli.mockResolvedValueOnce({ exitCode: 1, stdout: '' })
  const accepted = await runVisual(open, job, 'confirm', guard)
  expect(accepted.remote?.taskId).toBe('123')
  expect(cli.mock.calls.at(-1)![0]).toContain(verb)
  const ready = await runVisual(open, { ...job, ...accepted }, 'status', guard)
  expect(ready.remote?.ready).toBe('true')
  expect(cli.mock.calls.at(-1)![0]).toContain('123')
  expect(cli.mock.calls.at(-1)![0]).not.toContain(verb)
  const lost = await runVisual(open, job, 'confirm', guard)
  expect(lost.status).toBe('unknown')
  await runVisual(open, { ...job, ...lost }, 'status', guard)
  expect(cli.mock.calls.filter(([args]) => args[0] !== 'capabilities')).toHaveLength(3)
  expect(fetchMock).not.toHaveBeenCalled()
})

it('submits a bound ComfyUI workflow to the selected local server once', async () => {
  const { root, open } = await fixture()
  vi.stubEnv('ONEIRON_COMFYUI_DIR', root)
  vi.stubEnv('ONEIRON_COMFYUI_URL', 'http://127.0.0.1:8999')
  await writeFile(join(root, 'art.json'), JSON.stringify({ 1: { class_type: 'CLIPTextEncode', inputs: { text: '{{prompt}}' } },
    2: { class_type: 'SaveImage', inputs: {} }, 3: { class_type: 'KSampler', inputs: { seed: 619, steps: 20, cfg: ['4', 0] } } }))
  cli.mockImplementationOnce(async (args: string[]) => {
    expect(args).toContain('local')
    expect(args).toContain('8999')
    const graph = JSON.parse(await readFile(args[args.indexOf('--workflow') + 1], 'utf8'))
    expect(graph[1].inputs.text).toBe('山雨')
    expect(graph[3].inputs).toEqual({ seed: 0, steps: 30, cfg: ['4', 0] })
    return { exitCode: 0, stdout: '{"data":{"prompt_id":"P"}}' }
  })
  const job = draft('comfyui-cli', 'art.json', 'image')
  Object.assign(job.input, { seed: 0, options: { steps: '30' } })
  const sent = await runVisual(open, job, 'confirm', guard)
  expect(sent.remote).toMatchObject({ output: '2', taskId: 'P' })
  fetchMock.mockResolvedValueOnce(Response.json({ P: { status: { completed: true }, outputs: { 2: { images: [{ filename: 'a.png' }] } } } }))
  expect((await runVisual(open, { ...job, ...sent }, 'status', guard)).remote?.ready).toBe('true')
  expect(cli).toHaveBeenCalledOnce()
})

it('uses Vidu JSON task receipts and does not submit a lost request again', async () => {
  const { open } = await fixture()
  const job = draft('vidu', 'text2video:3.1', 'video')
  cli.mockResolvedValueOnce({ stdout: '{"ok":true,"task_id":"V"}', exitCode: 0 })
    .mockResolvedValueOnce({ stdout: '{"ok":true,"task_id":"V","state":"success"}', exitCode: 0 })
  const result = await runVisual(open, job, 'confirm', guard)
  expect((await runVisual(open, { ...job, ...result }, 'status', guard)).remote?.ready).toBe('true')
  expect(cli).toHaveBeenLastCalledWith(['--format', 'json', 'task', 'get', 'V'])
  expect((await runVisual(open, { ...job, status: 'unknown' }, 'confirm', guard)).status).toBe('unknown')
  expect(cli).toHaveBeenCalledTimes(2)
})

it('binds only workflow inputs, selects the saved output, and downloads without cloud credentials', async () => {
  const { root, open } = await fixture()
  vi.stubEnv('ONEIRON_COMFYUI_DIR', root)
  vi.stubEnv('ONEIRON_COMFYUI_URL', 'http://127.0.0.1:8188')
  const graph = { 1: { class_type: 'CLIPTextEncode', inputs: { text: 'style {{prompt}}' } },
    2: { class_type: 'CLIPTextEncode', inputs: { text: 'negative' } }, 3: { class_type: 'SaveImage', inputs: {} } }
  await writeFile(join(root, 'art.json'), JSON.stringify(graph))
  const { models } = await providerModels('comfyui', 'image', guard)
  expect(models[0].model).toBe('art.json')
  expect(fetchMock).not.toHaveBeenCalled()
  const job = draft('comfyui', 'art.json', 'image')
  fetchMock.mockResolvedValueOnce(Response.json({ prompt_id: 'P' }))
    .mockResolvedValueOnce(Response.json({ P: { status: { completed: true }, outputs: {
      3: { images: [{ filename: 'image.png', subfolder: 'my folder', type: 'output' }] } } } }))
    .mockResolvedValueOnce(new Response('fixture', { headers: { 'Content-Type': 'image/png' } }))
  const sent = await runVisual(open, job, 'confirm', guard)
  const graphSent = JSON.parse(String(fetchMock.mock.calls[0][1]?.body)).prompt
  expect(graphSent[1].inputs.text).toBe('style 山雨')
  expect(graphSent[2]).toEqual(graph[2])
  const result = await runVisual(open, { ...job, ...sent }, 'confirm', guard)
  expect(await readFile(result.files![0], 'utf8')).toBe('fixture')
  expect(fetchMock.mock.calls[2]).toEqual(['http://127.0.0.1:8188/view?filename=image.png&subfolder=my+folder&type=output'])
})

it('uploads the selected ComfyUI image before queuing the saved video node', async () => {
  const { root, open } = await fixture()
  vi.stubEnv('ONEIRON_COMFYUI_DIR', root)
  vi.stubEnv('ONEIRON_COMFYUI_URL', 'http://127.0.0.1:8188')
  await writeFile(join(root, 'video.json'), JSON.stringify({
    1: { class_type: 'CLIPTextEncode', inputs: { text: '{{prompt}}' } },
    2: { class_type: 'LoadImage', _meta: { title: 'Oneiron Image' }, inputs: { image: 'old.png' } },
    3: { class_type: 'SaveVideo', inputs: {} }
  }))
  await writeFile(join(root, 'source.png'), 'fixture')
  open.project.assets.push({ id: 'a', path: 'source.png', kind: 'image', name: 'source', folder: '', tags: [], updatedAt: 0 })
  const job = draft('comfyui', 'video.json', 'video')
  job.input.assetIds = ['a']
  fetchMock.mockResolvedValueOnce(Response.json({ name: 'new.png', subfolder: 'input1' }))
    .mockResolvedValueOnce(Response.json({ prompt_id: 'P' }))
  const result = await runVisual(open, job, 'confirm', guard)
  expect(result.remote).toMatchObject({ taskId: 'P', output: '3' })
  expect(fetchMock.mock.calls[0][0]).toContain('/upload/image')
  expect(JSON.parse(String(fetchMock.mock.calls[1][1]?.body)).prompt[2].inputs.image).toBe('input1/new.png')
})

it.runIf(hasMediaTools).each(['elevenlabs', 'elevenlabs-cli'])('imports a synchronous %s MP3 into the project', async provider => {
  const { root, open } = await fixture()
  const projects = { checkpoint: async (value: OpenProject) => value } as CreationProjects
  const input = { provider: 'local', kind: 'audio', mode: 'sfx', prompt: 'rain', assetIds: [] }
  const prepared = await runGeneration(projects, open, 'generate.prepare', { inputs: [input] }, 'window', guard)
  const mp3 = await media('-f', 'lavfi', '-i', 'anullsrc', '-t', '0.2', '-f', 'mp3', 'pipe:1')
  if (provider === 'elevenlabs-cli') cli.mockImplementationOnce(async (args: string[], body: string) => {
    expect(args.slice(0, 2)).toEqual(['text-to-sound-effects', 'convert'])
    expect(JSON.parse(body)).toMatchObject({ text: 'rain', loop: false, prompt_influence: 0.5 })
    await writeFile(args[args.indexOf('--output') + 1], mp3)
    return { exitCode: 0, stdout: '' }
  })
  else fetchMock.mockResolvedValueOnce(new Response(new Uint8Array(mp3), { headers: { 'Content-Type': 'audio/mpeg' } }))
  const { project } = await runGeneration(projects, prepared, 'generate.confirm',
    { ids: [prepared.project.jobs[0].id], audioProvider: provider, audioOptions: { loop: 'false', prompt_influence: '0.5' } }, 'window', guard)
  expect(project.jobs[0]).toMatchObject({ status: 'done', input: { provider } })
  expect(project.assets[0].id).toBe(project.jobs[0].outputId)
  expect(await readFile(join(root, project.assets[0].path))).toEqual(mp3)
})

it('keeps audio drafts local until an explicit window request and never sends the cue sheet', async () => {
  const { open } = await fixture()
  const projects = { checkpoint: async (value: OpenProject) => value } as CreationProjects
  const input = { provider: 'local', kind: 'audio', mode: 'tts', prompt: '台词', voice: 'Voice', cueSheet: 'private', assetIds: [] }
  const prepared = await runGeneration(projects, open, 'generate.prepare', { inputs: [input] }, 'window', guard)
  const args = { ids: [prepared.project.jobs[0].id], audioProvider: 'elevenlabs' }
  await expect(runGeneration(projects, prepared, 'generate.confirm', args, 'agent', guard)).rejects.toThrow()
  expect(fetchMock).not.toHaveBeenCalled()
  fetchMock.mockResolvedValueOnce(new Response(null, { status: 401 }))
  const result = await runGeneration(projects, prepared, 'generate.confirm', args, 'window', guard)
  expect(result.project.jobs[0].status).toBe('failed')
  expect(JSON.parse(String(fetchMock.mock.calls[0][1]?.body))).toEqual({ text: '台词', model_id: 'eleven_multilingual_v2' })
})
