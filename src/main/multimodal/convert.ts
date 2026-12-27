import type { ImageContent } from '@earendil-works/pi-ai'
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { findTool } from '../external-tools'
import { run } from '../speech/local'
import { recognize } from '../speech/service'
import { readSpeech, speechFile } from '../speech/settings'

interface Options { frames: number; pdfPages: number; profile: string; signal: AbortSignal; vision: boolean }
interface Conversion { text: string; images: ImageContent[] }

async function transcribe(file: string, { profile, signal }: Options) {
  const config = await readSpeech(speechFile(profile))
  if (config.recognition === 'openai' || !config.recognitionModel) throw new Error('请在语音服务中配置本机识别模型')
  return (await recognize(config, file, signal)).text
}

async function frames(file: string, cwd: string, { frames: count, signal }: Options) {
  const input = ['-v', 'error', '-protocol_whitelist', 'file', '-i', `file:${file}`]
  let select = ''
  if (count > 1) {
    try {
      await run(await findTool('ffprobe'), [...input, '-select_streams', 'v:0', '-show_entries', 'stream=duration:format=duration',
        '-of', 'json', '-o', 'probe.json'], cwd, signal)
      const probe = JSON.parse(await readFile(join(cwd, 'probe.json'), 'utf8'))
      const duration = Number(probe.streams?.[0]?.duration) || Number(probe.format?.duration)
      // Select the first real frame in each interval, including the first frame of short GIFs.
      if (duration > 0) select = `setpts=PTS-STARTPTS,select='gte(t,selected_n*${duration / count})',`
    } catch { signal.throwIfAborted() } // Without timing information retain the first available frames.
  }
  await run(await findTool('ffmpeg'), ['-nostdin', ...input, '-map', '0:v:0', '-vf',
    `${select}scale='min(iw,1280)':'min(ih,1280)':force_original_aspect_ratio=decrease`,
    '-fps_mode', 'vfr', '-frames:v', String(count), '-q:v', '3', 'image-%d.jpg'], cwd, signal)
}

async function pdf(file: string, cwd: string, { pdfPages, vision, signal }: Options) {
  const last = String(pdfPages)
  try { await run('pdftotext', ['-enc', 'UTF-8', '-l', last, file, 'pages.txt'], cwd, signal) }
  catch { signal.throwIfAborted() }
  const text = await readFile(join(cwd, 'pages.txt'), 'utf8').catch(() => '')
  if (vision) {
    // Poppler separates pages with form feeds. Render only gaps in mixed text/scan documents.
    const pages = text.replace(/\f$/, '').split('\f')
    const render = async (first: number, end: string) => {
      try {
        await run('pdftoppm', ['-f', String(first), '-l', end, '-scale-to', '1600', '-jpeg', file, 'image'], cwd, signal)
      } catch { signal.throwIfAborted() }
    }
    if (!text.trim()) await render(1, last)
    else for (let i = 0; i < pages.length; i++) {
      if (pages[i].trim()) continue
      const first = i + 1
      while (i + 1 < pages.length && !pages[i + 1].trim()) i++
      await render(first, String(i + 1))
    }
  }
  return text.trim().replaceAll('\f', '\n\n')
}

export async function convertMedia(file: string, kind: 'audio' | 'video' | 'gif' | 'pdf', options: Options): Promise<Conversion> {
  const { signal, vision } = options
  signal.throwIfAborted()
  file = resolve(file)
  const visual = vision && options.frames > 0 && (kind === 'video' || kind === 'gif')
  let text = ''
  if (kind === 'audio' || kind === 'video') {
    try { text = await transcribe(file, options) }
    catch (error) {
      signal.throwIfAborted()
      if (!visual) throw error
    }
  }
  signal.throwIfAborted()
  if (!visual && (kind !== 'pdf' || options.pdfPages <= 0)) return { text, images: [] }
  const cwd = await mkdtemp(join(tmpdir(), 'oneiron-media-'))
  try {
    if (kind === 'pdf') {
      text = await pdf(file, cwd, options)
    } else {
      try { await frames(file, cwd, options) }
      catch { signal.throwIfAborted() } // A damaged tail can leave usable frames and a complete transcript.
    }
    const images: ImageContent[] = []
    const files = (await readdir(cwd)).filter(name => /^image-\d+\.jpg$/.test(name))
    for (const name of files.sort((a, b) => a.localeCompare(b, 'en', { numeric: true }))) {
      signal.throwIfAborted()
      const bytes = await readFile(join(cwd, name)).catch(() => undefined)
      if (bytes?.length && bytes.at(-2) === 0xff && bytes.at(-1) === 0xd9) {
        images.push({ type: 'image', mimeType: 'image/jpeg', data: bytes.toString('base64') })
      }
    }
    signal.throwIfAborted()
    if (!text && !images.length) throw new Error(kind === 'pdf' ? '未提取到 PDF 内容，请检查 Poppler 工具和文档' : '未提取到画面，请检查 FFmpeg 和文件格式')
    return { text, images }
  } finally { await rm(cwd, { recursive: true, force: true }) }
}
