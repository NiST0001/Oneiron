import { existsSync } from 'node:fs'
import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'
import * as programs from '../../../../src/main/creation/programs'
import { livePlan } from '../../../../src/main/creation/render'
import { defaults, speechFile } from '../../../../src/main/speech/settings'
import * as speech from '../../../../src/main/speech/service'
import { transcribe } from '../../../../src/main/creation/transcribe'
import { mediaRoot } from '../fixtures'

afterEach(() => { vi.restoreAllMocks() })

async function fixture() {
  const root = await mediaRoot('oneiron 转写-', 'ffmpeg')
  const model = join(root, "model's [zh],1.bin")
  await writeFile(model, '')
  const sequence: Sequence = { id: 's', name: '', width: 64, height: 48, fps: 30000, fpsDen: 1001,
    sampleRate: 48000, updatedAt: 1, bus: { volume: 0.5 }, tracks: [
      { id: 'track', name: '', kind: 'audio', start: 0, duration: 90,
        clips: [{ id: 'c', assetId: 'voice', start: 6, duration: 75, offset: 0 }] }
    ] }
  const open: OpenProject = {
    entry: { id: 'p', name: 'p', file: join(root, 'p.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: 'p', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [], sequences: [sequence],
      assets: [{ id: 'voice', name: 'voice', kind: 'audio', path: 'voice.wav', tags: [], folder: '', updatedAt: 1 }] }
  }
  return { open, sequence, model }
}

it('默认语音识别沿工程混音和真实帧率转换，外部接口需明确选择', async () => {
  const { open, sequence } = await fixture()
  const profile = join(open.entry.file, '..')
  await writeFile(speechFile(profile), JSON.stringify({ ...defaults, recognition: 'openai', recognitionModel: 'whisper-1' }))
  const recognize = vi.spyOn(speech, 'recognize').mockResolvedValue({ text: '一', segments: [{ startMs: 200, endMs: 1020, text: '一' }] })
  await expect(transcribe(open, sequence, {}, profile)).rejects.toThrow('允许发送')
  expect(recognize).not.toHaveBeenCalled()
  await expect(transcribe(open, sequence, { remote: true }, profile)).resolves.toMatchObject([{ start: 6, duration: 25, text: '一' }])
  expect(recognize.mock.calls[0][1]).toEqual(expect.objectContaining({ graph: livePlan(open, sequence.id).audio!.graph }))
})

it('本机 Whisper 使用时间线混音，将分段边界按工程帧率转换，保留原序列并清理临时文件', async () => {
  const { open, sequence, model } = await fixture()
  const audio = livePlan(open, sequence.id).audio!
  const run = vi.spyOn(programs, 'runMedia').mockImplementation(async (_tool, cwd) => {
    await writeFile(join(cwd, 'speech.srt'), '1\n00:00:00,200 --> 00:00:01,020\n你好\n\n2\n00:00:01,020 --> 00:00:02,000\n世界\n')
    return { exitCode: 0, durationMs: 1, cancelled: false, timedOut: false }
  })
  const profile = join(open.entry.file, '..')
  await writeFile(speechFile(profile), JSON.stringify({ ...defaults, language: 'zh' }))
  const captions = await transcribe(open, sequence, { model }, profile)
  expect(captions).toMatchObject([{ start: 6, duration: 25, text: '你好' }, { start: 31, duration: 29, text: '世界' }])
  expect(sequence.captions).toBeUndefined()
  expect(sequence.updatedAt).toBe(1)
  const [tool, cwd, args] = run.mock.calls[0]
  expect(tool).toBe('ffmpeg')
  expect(args).toContain(`file:${audio.sources[0]}`)
  const graph = args[args.indexOf('-filter_complex') + 1]
  expect(graph.startsWith(`${audio.graph},aresample=16000:ochl=mono,whisper=model=`)).toBe(true)
  expect(graph).toContain('\\[zh\\]\\,1.bin')
  expect(graph).toContain('language=\\\'zh\\\'')
  expect(existsSync(cwd)).toBe(false)
})

it('仅接收明确的本机模型路径，滤镜失败时清理工作目录', async () => {
  const { open, sequence, model } = await fixture()
  const run = vi.spyOn(programs, 'runMedia').mockResolvedValue({ exitCode: 1, durationMs: 1, cancelled: false, timedOut: false })
  for (const value of [undefined, 'ggml.bin', 'https://example.org/model.bin']) {
    await expect(transcribe(open, sequence, { model: value })).rejects.toThrow('绝对路径')
  }
  expect(run).not.toHaveBeenCalled()
  await expect(transcribe(open, sequence, { model })).rejects.toThrow('whisper 滤镜')
  expect(existsSync(run.mock.calls[0][1])).toBe(false)
})
