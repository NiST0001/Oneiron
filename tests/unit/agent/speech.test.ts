import { deferred } from '../support/deferred'
import { existsSync } from 'node:fs'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { subtitles, synthesize, transcript } from '../../../src/main/speech/service'
import { createNativeP4CommandsDomain } from '../../../src/host/native/business/commands'
import { permissionExecutionCategories } from '../../../src/main/tool-permissions'
import { createSpeechRuntime, createSpeechTool } from '../../../src/main/speech/tool'
import { recordPermissionIntent } from '../../../src/host/policy-client'
import { createPermissionToolWrapper } from '../../../src/main/agent/permission-runtime'
import type { AgentTool } from '@earendil-works/pi-agent-core'
import { defaults, speechFile, SpeechStore } from '../../../src/main/speech/settings'

const roots: string[] = []
async function temp() { const root = await mkdtemp(join(tmpdir(), 'speech-')); roots.push(root); return root }
afterEach(async () => { vi.unstubAllEnvs(); vi.unstubAllGlobals(); await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true }))) })

it('preserves timestamps and speaker labels in subtitle output', () => {
  const result = transcript({ segments: [{ start: 0.123, end: 1.987, text: '你好', speaker: 'A' }] })
  expect(transcript(subtitles(result, true)).segments).toEqual([{ startMs: 123, endMs: 1987, text: 'A: 你好' }])
  expect(subtitles(result, false)).toContain('00:00:00,123 --> 00:00:01,987')
  expect(() => subtitles(transcript({ text: '无时间码' }), false)).toThrow('时间戳')
})

it('persists speech choices separately and preserves a malformed profile', async () => {
  const dir = await temp(), store = new SpeechStore(dir)
  expect(await store.read()).toEqual(defaults)
  await store.save({ ...defaults, recognition: 'funasr' }, () => {})
  expect((await store.read()).recognition).toBe('funasr')
  await writeFile(speechFile(dir), '{')
  await expect(store.save(defaults, () => {})).rejects.toThrow()
  expect(await readFile(speechFile(dir), 'utf8')).toBe('{')
  await store.shutdown()
})

function speechClient(root: string, id: string) {
  const tool = createSpeechTool(speechFile(root))
  return async (args: Parameters<typeof tool.execute>[1]) => {
    const [item] = (await tool.execute(id, args, undefined, undefined, {} as Parameters<typeof tool.execute>[4])).content
    if (item.type !== 'text') throw Error('expected speech result')
    return JSON.parse(item.text)
  }
}

it.runIf(existsSync('/usr/bin/ffmpeg'))('converts local PCM with FFmpeg, parses mock STT and reuses the transcript offline', async () => {
  const root = await temp(), file = join(root, 'test.wav')
  vi.stubEnv('ONEIRON_CREATION_FFMPEG', '/usr/bin/ffmpeg')
  vi.stubEnv('ONEIRON_STT_API_KEY', 'fixture')
  const pcm = Buffer.alloc(44 + 16000)
  pcm.write('RIFF'); pcm.writeUInt32LE(pcm.length - 8, 4); pcm.write('WAVEfmt ', 8)
  pcm.writeUInt32LE(16, 16); pcm.writeUInt16LE(1, 20); pcm.writeUInt16LE(1, 22)
  pcm.writeUInt32LE(8000, 24); pcm.writeUInt32LE(16000, 28); pcm.writeUInt16LE(2, 32); pcm.writeUInt16LE(16, 34)
  pcm.write('data', 36); pcm.writeUInt32LE(16000, 40)
  await writeFile(file, pcm)
  await writeFile(speechFile(root), JSON.stringify({ ...defaults, recognition: 'openai', recognitionUrl: 'http://localhost/v1', recognitionModel: 'whisper-1' }))
  const call = vi.fn(async (_url: string, options: RequestInit) => {
    expect(new Headers(options.headers).get('authorization')).toBe('Bearer fixture')
    const audio = (options.body as FormData).get('file') as Blob
    expect(Buffer.from(await audio.arrayBuffer()).readUInt32LE(24)).toBe(16000)
    return Response.json({ language: 'zh', segments: [{ start: 0, end: 1, text: '你好' }] })
  })
  vi.stubGlobal('fetch', call)
  const read = speechClient(root, 's')
  expect(await read({ op: 'transcribe', file, remote: true })).toMatchObject({ text: '你好', language: 'zh' })
  expect(await read({ op: 'search', query: '好', taskId: 's' })).toMatchObject({ matches: [{ startMs: 0, endMs: 1000 }] })
  await read({ op: 'subtitles', taskId: 's', output: join(root, 'test.srt') })
  expect(await readFile(join(root, 'test.srt'), 'utf8')).toContain('你好')
  expect(call).toHaveBeenCalledTimes(1)
})

async function backgroundSpeech() {
  const root = await temp()
  await writeFile(speechFile(root), JSON.stringify({ ...defaults, synthesis: 'openai', synthesisUrl: 'http://localhost/v1', synthesisModel: 'voice' }))
  const release = vi.fn(async (_id: string) => {})
  const runtime = createSpeechRuntime(speechFile(root), {
    beginExecution: async request => ({ leaseId: `lease-${request.toolCallId}` }), endExecution: release,
    getQuestionSettings: async () => { throw Error('unexpected') }, retire() {}, shutdown: async () => {}
  })
  const wrapped = createPermissionToolWrapper(runtime.policy, { cwd: root,
    categories: (name, args) => permissionExecutionCategories(name, args, root) })(runtime.tool as unknown as AgentTool)
  let call = 0
  const invoke = async (args: Parameters<typeof runtime.tool.execute>[1]) => {
    const id = String(++call)
    recordPermissionIntent({ toolName: wrapped.name, toolCallId: id, input: args }, { cwd: root })
    const [item] = (await wrapped.execute(id, args)).content
    if (item.type !== 'text') throw Error('expected speech result')
    return JSON.parse(item.text)
  }
  const output = join(root, 'voice.wav')
  const start = () => invoke({ op: 'synthesize', remote: true, background: true, output, text: '一' })
  return { invoke, start, release, output, shutdown: runtime.shutdown }
}

it('uses a returned task ID for cancellation and keeps the SDK lease through transport settlement', async () => {
  const { invoke, start, release, shutdown } = await backgroundSpeech()
  const response = deferred<Response>(), started = deferred<AbortSignal>()
  vi.stubGlobal('fetch', (_url: string, options: RequestInit) => { started.resolve(options.signal!); return response.promise })
  const { taskId } = await start()
  const signal = await started.promise
  expect(await invoke({ op: 'status' })).toEqual([{ taskId, state: 'running' }])
  expect(await invoke({ op: 'cancel', taskId })).toMatchObject({ state: 'running', cancellationRequested: true })
  expect(signal.aborted).toBe(true)
  await expect(invoke({ op: 'forget', taskId })).rejects.toThrow('先结束')
  expect(release).not.toHaveBeenCalledWith('lease-1')
  response.reject(signal.reason)
  await vi.waitFor(() => expect(release).toHaveBeenCalledWith('lease-1'))
  expect(await invoke({ op: 'result', taskId })).toEqual({ taskId, state: 'cancelled' })
  await invoke({ op: 'forget', taskId })
  expect(await invoke({ op: 'status' })).toEqual([])
  await shutdown()
})

it('retrieves finished background WAV receipts and errors without resubmission', async () => {
  const { start, invoke, output, release, shutdown } = await backgroundSpeech()
  const fetch = vi.fn(async () => new Response('RIFF0000WAVE'))
  vi.stubGlobal('fetch', fetch)
  const { taskId } = await start()
  await vi.waitFor(() => expect(release).toHaveBeenCalledWith('lease-1'))
  expect(await invoke({ op: 'result', taskId })).toEqual({ taskId, state: 'completed', file: output, bytes: 12 })
  const other = await start()
  expect(await invoke({ op: 'result', taskId: other.taskId })).toMatchObject({ state: 'failed', error: expect.stringContaining('已存在') })
  expect(fetch).toHaveBeenCalledTimes(1)
  await shutdown()
})

it('aborts background transport and drains the original SDK permission on runtime shutdown', async () => {
  const { start, release, shutdown } = await backgroundSpeech()
  const response = deferred<Response>(), started = deferred<AbortSignal>(), end = deferred<void>()
  vi.stubGlobal('fetch', (_url: string, options: RequestInit) => { started.resolve(options.signal!); return response.promise })
  release.mockReturnValueOnce(end.promise)
  await start()
  const signal = await started.promise
  const done = vi.fn(), closing = shutdown().then(done)
  expect(signal.aborted).toBe(true)
  expect(release).not.toHaveBeenCalled()
  response.reject(signal.reason)
  await vi.waitFor(() => expect(release).toHaveBeenCalledWith('lease-1'))
  expect(done).not.toHaveBeenCalled()
  end.resolve()
  await closing
  expect(release).toHaveBeenCalledTimes(1)
})

it('keeps cancellation pending until the transport settles and releases a forgotten job', async () => {
  const root = await temp()
  await writeFile(speechFile(root), JSON.stringify({ ...defaults, synthesis: 'openai', synthesisUrl: 'http://localhost/v1', synthesisModel: 'voice' }))
  const started = deferred<AbortSignal>(), response = deferred<Response>()
  vi.stubGlobal('fetch', (_url: string, options: RequestInit) => { started.resolve(options.signal!); return response.promise })
  const invoke = speechClient(root, 'job')
  const pending = invoke({ op: 'synthesize', remote: true, output: join(root, 'voice.wav'), text: '一' })
  const signal = await started.promise
  const [{ taskId }] = await invoke({ op: 'status' })
  expect(await invoke({ op: 'cancel', taskId })).toMatchObject({ state: 'running', cancellationRequested: true })
  expect(signal.aborted).toBe(true)
  await expect(invoke({ op: 'forget', taskId })).rejects.toThrow('先结束')
  response.reject(signal.reason)
  await expect(pending).rejects.toThrow()
  expect(await invoke({ op: 'status' })).toEqual([{ taskId, state: 'cancelled' }])
  await invoke({ op: 'forget', taskId })
  expect(await invoke({ op: 'status' })).toEqual([])
})

it('runs confirmed desktop TTS without a model session or prompt', async () => {
  const profile = await temp()
  await writeFile(speechFile(profile), JSON.stringify({ ...defaults, synthesis: 'openai', synthesisUrl: 'http://localhost/v1', synthesisModel: 'voice' }))
  const call = vi.fn(async () => new Response('RIFF0000WAVE'))
  vi.stubGlobal('fetch', call)
  const domain = createNativeP4CommandsDomain({ speechProfile: profile, captureExisting: () => { throw Error('unexpected runtime') },
    executeDesktopCommand: async () => { throw Error('unexpected command') } })
  const context = { target: null, ownerId: 1, intentRevision: 1, assertCurrent: () => {} }
  const rawSlash = '/tts 你好'
  await expect(domain.execute('execute', { rawSlash }, context)).resolves.toMatchObject({ status: 'unavailable' })
  expect(call).not.toHaveBeenCalled()
  await expect(domain.execute('execute', { rawSlash, confirmed: true }, context)).resolves.toMatchObject({ status: 'display', text: expect.stringContaining('.wav') })
  expect(call).toHaveBeenCalledTimes(1)
})

it('keeps remote speech opt-in and enforces the network permission category', async () => {
  const root = await temp()
  await writeFile(speechFile(root), JSON.stringify({ ...defaults, synthesis: 'openai', synthesisModel: 'tts' }))
  const tool = createSpeechTool(speechFile(root))
  const execute = tool.execute as (id: string, args: { op: string }) => Promise<unknown>
  await expect(execute('t', { op: 'synthesize' })).rejects.toThrow('remote')
  expect(permissionExecutionCategories(tool.name, { op: 'synthesize', remote: true }, root)).toEqual(['network', 'write', 'read', 'external'])
  expect(permissionExecutionCategories(tool.name, { op: 'models' }, root)).toEqual(['read', 'external'])
})

it('sends configured voice and speed to a mock TTS endpoint and preserves an existing output', async () => {
  const file = join(await temp(), 'voice.wav')
  const service = vi.fn(async (_url: string, _options: RequestInit) => new Response('RIFF0000WAVE'))
  vi.stubGlobal('fetch', service)
  const config = { ...defaults, synthesis: 'openai', synthesisModel: 'voice-model', synthesisUrl: 'http://localhost/v1/', voice: 'a', speed: '1.2' }
  await synthesize(config, '你好', file, new AbortController().signal)
  expect(service.mock.calls[0][0]).toBe('http://localhost/v1/audio/speech')
  expect(JSON.parse(String(service.mock.calls[0][1].body))).toMatchObject({ voice: 'a', speed: 1.2, input: '你好' })
  await expect(synthesize(config, '新内容', file, new AbortController().signal)).rejects.toMatchObject({ code: 'EEXIST' })
  expect(service).toHaveBeenCalledTimes(1)
  expect(await readFile(file, 'utf8')).toBe('RIFF0000WAVE')
})
