import { randomUUID } from 'node:crypto'
import { mkdir, rm } from 'node:fs/promises'
import { dirname, join, parse } from 'node:path'
import type { Asset, OpenProject } from '../../shared/creation'
import { importRendered } from './assets'
import type { Copy } from './assets/files'
import { byId, original, strings } from './assets/common'
import { decoderArgs, sourceColorFilters } from './color'
import { runMedia } from './programs'

type Args = Record<string, unknown>
const images = ['png', 'jpg', 'jpeg', 'webp']
const audio = ['wav', 'mp3', 'flac', 'm4a', 'ogg', 'opus']
const video = ['mp4', 'mov', 'webm', 'mkv']

async function run(tool: 'ffmpeg' | 'ffprobe', root: string, args: string[]) {
  let output = '', error = ''
  const result = await runMedia(tool, root, ['-v', 'error', ...args], chunk => {
    if (chunk.stream === 'stdout') output += chunk.text
    else error += chunk.text
  })
  if (!result || result.spawnNotExecuted) throw new Error(`请配置本机 ${tool}`)
  if (result.spawnError || result.exitCode !== 0) throw new Error(error.trim() || `${tool} 处理失败`)
  return output
}

function dimension(value: unknown, fallback: number) {
  if (value === undefined) return fallback
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 1) throw new Error('请用正整数指定尺寸、列数和帧数')
  return value
}

function contactSheet(assets: Asset[], args: Args) {
  if (assets.some(a => a.kind === 'audio')) throw new Error('联系表仅支持图片和视频')
  const sample = assets.length === 1 && assets[0].kind === 'video'
  const count = sample ? dimension(args.frames, 12) : assets.length
  const columns = Math.min(count, dimension(args.columns, Math.ceil(Math.sqrt(count))))
  const rows = Math.ceil(count / columns)
  const w = dimension(args.tileWidth, 320), h = dimension(args.tileHeight, 180)
  const fit = `format=rgb24,scale=${w}:${h}:force_original_aspect_ratio=decrease,pad=${w}:${h}:(ow-iw)/2:(oh-ih)/2,setsar=1`
  const filters = assets.map((asset, i) => {
    const chain = sourceColorFilters(asset)
    chain.push('setpts=PTS-STARTPTS')
    if (sample && count > 1) {
      if (!asset.duration) throw new Error('请先读取视频时长')
      chain.push(`fps=${count}/${asset.duration}:round=up`, fit, `tpad=stop_mode=clone:stop=${count}`, `tile=${columns}x${rows}:nb_frames=${count}`)
    } else chain.push('trim=end_frame=1', fit)
    return `[${i}:V:0]${chain.join(',')}[v${i}]`
  })
  if (assets.length > 1) {
    const inputs = assets.map((_, i) => `[v${i}]`).join('')
    const layout = assets.map((_, i) => `${i % columns * w}_${Math.floor(i / columns) * h}`).join('|')
    filters.push(`${inputs}xstack=inputs=${count}:layout=${layout}:fill=black[sheet]`)
  }
  return ['-filter_complex', filters.join(';'), '-map', assets.length > 1 ? '[sheet]' : '[v0]', '-frames:v', '1']
}

function convert(asset: Asset, format: string, args: Args, extract: boolean) {
  if (audio.includes(format)) {
    if (asset.kind === 'image') throw new Error('请提供音频或有声视频')
    const stream = args.audioStream ?? 0
    if (typeof stream !== 'number' || !Number.isSafeInteger(stream) || stream < 0) throw new Error('音轨编号从 0 开始')
    return ['-map', `0:a:${stream}`, '-vn']
  }
  const still = images.includes(format)
  if (extract || (still ? asset.kind === 'audio' : !video.includes(format) || asset.kind !== 'video')) {
    throw new Error('请选择与原件匹配的输出格式')
  }
  const filters = sourceColorFilters(asset)
  if (args.width !== undefined || args.height !== undefined) {
    filters.push(`scale=${dimension(args.width, -2)}:${dimension(args.height, -2)}`)
  }
  if (!still) filters.push('pad=ceil(iw/2)*2:ceil(ih/2)*2', 'format=yuv420p')
  return ['-map', '0:V:0', ...(filters.length ? ['-vf', filters.join(',')] : []),
    ...(still ? ['-frames:v', '1'] : ['-map', '0:a?'])]
}

export async function mediaTools(open: OpenProject, op: string, args: Args, guard: () => void, copy?: Copy) {
  const root = dirname(open.entry.file)
  const ids = strings(args.assetIds ?? [args.assetId])
  const assets = ids.map(byId(open.project.assets).get)
  const [first] = assets
  if (!first || assets.some(a => a.kind === 'text')) throw new Error('请选择媒体素材')
  const input = (a: Asset) => ['-protocol_whitelist', 'file,pipe', '-i', `file:${join(root, a.path)}`]
  if (op === 'assets.metadata') {
    const reports = []
    for (const asset of assets) {
      guard()
      const data = await run('ffprobe', root, [...input(asset), '-show_entries',
        'format=format_name,duration,size,bit_rate,start_time:format_tags:stream:stream_tags:stream_disposition:stream_side_data', '-of', 'json'])
      const { format, streams } = JSON.parse(data)
      reports.push({ assetId: asset.id, name: asset.name, format, streams })
    }
    return { assets: reports }
  }
  const sheet = op === 'assets.contactSheet', extract = op === 'assets.extractAudio'
  if (!sheet && !extract && op !== 'assets.convert') throw new Error(`未知媒体操作：${op}`)
  if (!sheet && assets.length !== 1) throw new Error('请指定单个原件')
  const format = String(args.format ?? (sheet ? 'png' : extract ? 'wav' : '')).toLowerCase()
  if (sheet && !images.includes(format)) throw new Error('联系表请选择图片格式')
  const output = sheet ? contactSheet(assets, args) : convert(first, format, args, extract)
  const file = join(root, 'Cache', `${randomUUID()}.${format}`)
  const title = sheet ? '联系表' : `${parse(first.name).name} · ${extract ? '提取音频' : '转换'}`
  const name = typeof args.name === 'string' && args.name.trim() ? args.name.trim() : title
  guard()
  await mkdir(dirname(file), { recursive: true })
  try {
    await run('ffmpeg', root, ['-nostdin', ...assets.flatMap(a => [...decoderArgs(a.videoDecoder), ...input(a)]),
      ...output, '-abort_on', 'empty_output', `file:${file}`])
    guard()
    const asset = await importRendered(open, file, String(args.folderId ?? 'folder:'),
      name.toLowerCase().endsWith(`.${format}`) ? parse(name).name : name, copy)
    return { asset: original(asset), sourceIds: ids }
  } finally {
    await rm(file, { force: true })
  }
}
