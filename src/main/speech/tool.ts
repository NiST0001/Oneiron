import { randomUUID } from 'node:crypto'
import { isAbsolute, extname } from 'node:path'
import { writeFile } from 'node:fs/promises'
import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import { ONEIRON_TOOLS } from '../../shared/capabilities'
import type { PermissionRuntimeChannel } from '../../shared/desktop-protocol/policy-runtime'
import { readSpeech } from './settings'
import { recognize, subtitles, synthesize, type Transcript } from './service'

const parameters = Type.Object({
  op: Type.Enum(['models', 'transcribe', 'detectLanguage', 'segments', 'diarize', 'search', 'subtitles', 'synthesize', 'status', 'result', 'cancel', 'forget'], { type: 'string' }),
  file: Type.Optional(Type.String()), output: Type.Optional(Type.String()), text: Type.Optional(Type.String()),
  language: Type.Optional(Type.String()), hotwords: Type.Optional(Type.String()), query: Type.Optional(Type.String()),
  taskId: Type.Optional(Type.String()), remote: Type.Optional(Type.Boolean()), background: Type.Optional(Type.Boolean())
})

type Job = {
  controller: AbortController
  state: 'running' | 'completed' | 'failed' | 'cancelled'
  transcript?: Transcript
  result?: Transcript | { language: string } | { file: string; bytes: number }
  error?: string
}

type Background = (callId: string, run: () => Promise<void>) => void

// The SDK ends its wrapper when the task receipt returns. Keep the original
// admission until both that wrapper and the underlying work have finished.
export function createSpeechRuntime(settings: string, channel: PermissionRuntimeChannel) {
  const lifetime = new AbortController()
  const leases = new Map<string, { callId: string; work?: Promise<void>; done: Promise<void>; finish(): void }>()
  let releaseError: unknown
  const policy: PermissionRuntimeChannel = {
    ...channel,
    async beginExecution(request, signal) {
      const lease = await channel.beginExecution(request, signal)
      if (request.toolName === ONEIRON_TOOLS.speech) {
        let finish!: () => void
        const done = new Promise<void>(resolve => { finish = resolve })
        leases.set(lease.leaseId, { callId: request.toolCallId, done, finish })
      }
      return lease
    },
    async endExecution(id) {
      const lease = leases.get(id)
      if (!lease) return channel.endExecution(id)
      const release = async () => {
        try {
          try { await lease.work } finally { await channel.endExecution(id) }
        } catch (error) {
          if (!lease.work) throw error
          releaseError = error
        } finally {
          leases.delete(id)
          lease.finish()
        }
      }
      if (!lease.work) return release()
      void release()
    }
  }
  const tool = createSpeechTool(settings, (id, run) => {
    const [lease, duplicate] = [...leases.values()].filter(entry => entry.callId === id && !entry.work)
    if (!lease || duplicate) throw new Error('语音任务缺少唯一的执行许可')
    lease.work = run()
  }, lifetime.signal)
  return { tool, policy, async shutdown() {
    lifetime.abort()
    await Promise.all([...leases.values()].map(lease => lease.done))
    if (releaseError) throw releaseError
  } }
}

export function createSpeechTool(settings: string, background?: Background, lifetime?: AbortSignal) {
  const jobs = new Map<string, Job>()
  async function invoke(id: string, args: import('typebox').Static<typeof parameters>, signal?: AbortSignal) {
    lifetime?.throwIfAborted()
    const { op, taskId, output, file, background: detached } = args
    const job = taskId ? jobs.get(taskId) : undefined
    if (taskId && !job) throw new Error('当前会话没有此语音任务')
    if (op === 'status') return [...jobs].filter(([key]) => !taskId || key === taskId).map(([key, j]) => ({ taskId: key, state: j.state,
      ...(j.state === 'running' && j.controller.signal.aborted && { cancellationRequested: true }) }))
    if (op === 'result') {
      if (!job) throw new Error('请指定语音任务编号')
      return { taskId, state: job.state, ...job.result, error: job.error }
    }
    if (op === 'cancel' || op === 'forget') {
      if (!job || !taskId) throw new Error('请指定语音任务编号')
      if (op === 'cancel') {
        if (job.state === 'running') job.controller.abort()
        return { taskId, state: job.state, cancellationRequested: job.controller.signal.aborted }
      }
      if (job.state === 'running') throw new Error('请先结束语音任务')
      return { forgotten: jobs.delete(taskId) }
    }
    if (op === 'search' || op === 'segments' || op === 'subtitles') {
      if (!job?.transcript) throw new Error('请指定已完成的识别任务 taskId')
      const { segments } = job.transcript
      if (op === 'segments') return { taskId, segments }
      if (op === 'search') {
        const query = args.query?.trim().toLowerCase()
        if (!query) throw new Error('请填写搜索词')
        return { taskId, matches: segments.filter(s => s.text.toLowerCase().includes(query)), found: job.transcript.text.toLowerCase().includes(query) }
      }
      if (!output || !isAbsolute(output) || !['.srt', '.vtt'].includes(extname(output).toLowerCase())) throw new Error('请指定新 SRT 或 VTT 文件的绝对路径')
      await writeFile(output, subtitles(job.transcript, extname(output).toLowerCase() === '.vtt'), { flag: 'wx', signal })
      return { taskId, output }
    }
    const config = await readSpeech(settings)
    if (op === 'models') return { recognition: config.recognition, recognitionModel: config.recognitionModel,
      synthesis: config.synthesis, synthesisModel: config.synthesisModel, voice: config.voice, language: config.language }
    const remote = (op === 'synthesize' ? config.synthesis : config.recognition) === 'openai'
    if (remote && !args.remote) throw new Error('调用兼容接口将发送音频或文字，可能收费，请明确指定 remote: true')
    if (op === 'diarize' && (!remote || !config.recognitionModel.endsWith('-diarize'))) throw new Error('请配置支持说话人分离的兼容模型')
    const key = detached || jobs.has(id) ? randomUUID() : id
    const current: Job = { controller: new AbortController(), state: 'running' }
    const stop = AbortSignal.any([current.controller.signal, ...(signal ? [signal] : []), ...(lifetime ? [lifetime] : [])])
    stop.throwIfAborted()
    const run = async () => {
      jobs.set(key, current)
      try {
        if (op === 'synthesize') {
          current.result = await synthesize(config, args.text ?? '', output ?? '', stop)
        } else {
          if (!file || !isAbsolute(file)) throw new Error('请指定音视频文件绝对路径')
          config.language = op === 'detectLanguage' ? 'auto' : args.language || config.language || 'auto'
          const result = await recognize(config, file, stop, args.hotwords)
          if (op === 'detectLanguage' && !result.language) throw new Error('当前识别引擎未提供语言检测结果')
          if (op === 'diarize' && !result.segments.some(s => s.speaker)) throw new Error('当前识别模型未提供说话人信息')
          current.transcript = result
          current.result = op === 'detectLanguage' ? { language: result.language! } : result
        }
        current.state = 'completed'
      } catch (error) {
        current.state = stop.aborted ? 'cancelled' : 'failed'
        if (!detached) throw error
        if (!stop.aborted) current.error = error instanceof Error ? error.message : String(error)
      }
    }
    if (detached) {
      if (!background) throw new Error('后台语音任务需要运行时许可')
      background(id, run)
      return { taskId: key, state: current.state }
    }
    await run()
    return { taskId: key, ...current.result }
  }
  return defineTool({ name: ONEIRON_TOOLS.speech, label: '语音服务', parameters,
    description: 'Speech service. models lists configured STT/TTS. transcribe, diarize or detectLanguage {file,language?,hotwords?} on absolute audio/video paths. synthesize {text,output} to a new absolute WAV path. OpenAI-compatible engines require remote:true (sends audio/text; may incur charges). By default calls wait for completion. Set background:true for recognition or synthesis to get a taskId immediately. Use status without arguments to list tasks, or pass taskId to status, result (including output or error), cancel (request only), forget (finished only), segments (milliseconds), search {query}, or subtitles {output} to a new absolute SRT/VTT. Tasks are local to this session runtime. Language and speaker information depend on the engine.',
    async execute(id, args, signal) {
      const data = await invoke(id, args, signal)
      return { content: [{ type: 'text' as const, text: JSON.stringify(data) }], details: { op: args.op } }
    }
  })
}
