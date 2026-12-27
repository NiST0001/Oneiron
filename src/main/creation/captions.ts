import { randomUUID } from 'node:crypto'
import { existsSync } from 'node:fs'
import { readFile, writeFile } from 'node:fs/promises'
import { extname } from 'node:path'
import type { Caption, Sequence } from '../../shared/creation'
import { windowsRoot } from './programs'

function milliseconds(code: string): number {
  const parts = /^(?:(\d+):)?([0-5]\d):([0-5]\d)[.,](\d{1,3})$/.exec(code)
  if (!parts) throw new Error(`字幕时间码无效：${code}`)
  const [, hours = '0', minutes, seconds, fraction] = parts
  return ((Number(hours) * 60 + Number(minutes)) * 60 + Number(seconds)) * 1000 + Number(fraction.padEnd(3, '0'))
}

function timecode(sequence: Pick<Sequence, 'fps' | 'fpsDen'>, frame: number, vtt: boolean): string {
  // Keep the numerator integral until rounding (12 frames at 24000/1001 = 500.5 ms).
  const ms = Math.round(frame * sequence.fpsDen * 1000 / sequence.fps)
  const two = (value: number) => Math.floor(value).toString().padStart(2, '0')
  const clock = `${two(ms / 3600000)}:${two(ms / 60000 % 60)}:${two(ms / 1000 % 60)}`
  return `${clock}${vtt ? '.' : ','}${String(ms % 1000).padStart(3, '0')}`
}

// Strip WebVTT cue markup before decoding escapes. Keep literal comparisons and line breaks in editable text.
function vttText(text: string): string {
  return text.replace(/<\/?(?:[cibu]|ruby|rt|v|lang)(?=[. \t>])[^>\n]*>|<(?:\d+:)?\d\d:\d\d\.\d{3}>/g, '')
    .replaceAll('&nbsp;', '\u00A0').replaceAll('&lrm;', '\u200E').replaceAll('&rlm;', '\u200F')
    .replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&')
}

export function parseCaptions(sequence: Pick<Sequence, 'fps' | 'fpsDen'>, source: string, vtt: boolean): Caption[] {
  const captions: Caption[] = []
  const at = (ms: number) => Math.round(ms * sequence.fps / (1000 * sequence.fpsDen))
  const blocks = source.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n')
    .replace(/^(?:[ \t]*\n)+|(?:\n[ \t]*)+$/g, '').split(/\n(?:[ \t]*\n)+/)
  for (const block of blocks) {
    if (vtt && /^(?:WEBVTT|NOTE|STYLE|REGION)(?:\s|$)/.test(block)) continue
    const lines = block.split('\n')
    const index = lines[0].includes('-->') ? 0 : 1 // Optional SRT number or WebVTT cue identifier.
    const timing = /^(\S+?)\s*-->\s*(\S+)(?:\s+.*)?$/.exec(lines[index]?.trim())
    if (!timing) throw new Error(`字幕缺少时间码：${lines[0]}`)
    const from = milliseconds(timing[1]), to = milliseconds(timing[2])
    if (to <= from) throw new Error(`字幕结束时间须晚于开始时间：${lines[index]}`)
    // Round the two absolute boundaries separately so adjacent cues share one frame cut.
    const start = at(from)
    const duration = Math.max(1, at(to) - start)
    let text = lines.slice(index + 1).join('\n').replace(/^\u00A0(?=[ \t\u00A0]*$)/gm, '')
    if (vtt) text = vttText(text)
    if (!text.trim()) throw new Error(`字幕缺少正文：${lines[index]}`)
    captions.push({ id: randomUUID(), start, duration, text })
  }
  if (!captions.length) throw new Error('未找到字幕')
  return captions.sort((a, b) => a.start - b.start)
}

export async function captionFile(sequence: Sequence, op: 'captions.import' | 'captions.export', file: string): Promise<void> {
  const ext = extname(file).toLowerCase()
  if (ext !== '.srt' && ext !== '.vtt') throw new Error('请指定 .srt 或 .vtt 字幕文件')
  const vtt = ext === '.vtt'
  if (op === 'captions.import') {
    sequence.captions = parseCaptions(sequence, await readFile(file, 'utf8'), vtt)
    sequence.updatedAt = Date.now()
    return
  }
  if (!sequence.captions?.length) throw new Error('视频中暂无字幕')
  await writeFile(file, formatCaptions(sequence, sequence.captions, vtt), { flag: 'wx' })
}

export function formatCaptions(sequence: Pick<Sequence, 'fps' | 'fpsDen'>, captions: Caption[], vtt: boolean): string {
  const cues = captions.toSorted((a, b) => a.start - b.start).map(({ start, duration, text }, index) => {
    const timing = `${timecode(sequence, start, vtt)} --> ${timecode(sequence, start + duration, vtt)}`
    // Prefix otherwise blank lines with one non-breaking space so they stay inside the cue.
    text = text.replace(/\r\n?/g, '\n').replace(/^[ \t\u00A0]*$/gm, '\u00A0$&')
    if (vtt) text = text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')
    return `${vtt ? '' : `${index + 1}\n`}${timing}\n${text}\n`
  })
  return (vtt ? 'WEBVTT\n\n' : '') + cues.join('\n')
}

// Quote the literal for drawtext's option parser, then escape it for the enclosing filtergraph.
function literal(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`.replace(/[\\'[\],;]/g, '\\$&')
}

// Desktop FFmpeg builds can include drawtext without Fontconfig. Pass a system font file directly.
function captionFont() {
  const candidates = process.platform === 'win32'
    ? ['msyh.ttc', 'simhei.ttf', 'arial.ttf'].map(file => `${windowsRoot().replaceAll('\\', '/')}/Fonts/${file}`)
    : process.platform === 'darwin' ? ['/System/Library/Fonts/PingFang.ttc', '/System/Library/Fonts/STHeiti Light.ttc'] : []
  const file = candidates.find(path => existsSync(path))
  return file ? `fontfile=${literal(file)}` : 'font=Noto Sans CJK SC'
}

// Use fixed cells and one baseline per line so changing the highlighted prefix never moves the text.
function karaokeCells({ text, duration, words }: Caption, size: number) {
  const parts = [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text)]
  const count = parts.filter(({ segment }) => segment.trim()).length
  const widths = [0]
  let line = 0, ordinal = 0, cursor = 0, word = 0
  const timings = words?.map(({ at, text: token }) => {
    const index = text.indexOf(token, cursor)
    if (index < 0 || !token || !Number.isSafeInteger(at) || at < 0) throw new Error('请按字幕正文顺序填写词语和相对起帧')
    cursor = index + token.length
    return { index, at }
  })
  const cells = []
  for (const { segment, index } of parts) {
    if (segment.includes('\n')) {
      widths[++line] = 0
      continue
    }
    const advance = size * (/^[\x20-\x7e]/.test(segment) ? 0.65 : 1)
    const center = widths[line] + advance / 2
    widths[line] += advance
    if (!segment.trim()) continue
    while (timings && word < timings.length && timings[word].index <= index) word++
    const at = timings?.length ? (timings[word - 1]?.at ?? timings[0].at) : Math.floor(ordinal++ * duration / count)
    cells.push({ segment, line, center, at })
  }
  return cells.map(cell => ({ ...cell, x: Math.round(cell.center - widths[cell.line] / 2),
    baseline: Math.round((widths.length - 1 - cell.line) * size * 1.4 + size * 0.25) }))
}

export function captionFilters(sequence: Sequence, frame?: number, first = 0): string[] {
  return captionPlan(sequence, frame, first).filters
}

export function captionPlan(sequence: Sequence, frame?: number, first = 0, stop = Infinity) {
  const filters: string[] = []
  const rows: { cue: Caption; bottom: number }[] = []
  let font: string | undefined
  let active: { end: number; bottom: number; top: number }[] = []
  for (const cue of (sequence.captions ?? []).toSorted((a, b) => a.start - b.start)) {
    const { start, duration, text, color = '#FFFFFF', size = Math.max(1, Math.round(sequence.height / 20)) } = cue
    if (start >= stop) break
    const end = start + duration
    if (!Number.isSafeInteger(start) || start < 0 || !Number.isSafeInteger(duration) || duration < 1) throw new Error('请填写有效字幕起帧和时长')
    if (typeof color !== 'string' || !/^#[\da-f]{6}$/i.test(color) || !Number.isSafeInteger(size) || size < 1) {
      throw new Error('字幕颜色请用 #RRGGBB，字号请填正整数')
    }
    if (frame !== undefined && start > frame) break
    if (!text.trim()) continue
    // Give overlapping cues a free vertical slot for their entire lifetime, including in single-frame previews.
    active = active.filter(row => row.end > start)
    const height = Math.ceil(size * 1.4 * text.split('\n').length)
    let bottom = 0, i = 0
    while (i < active.length && bottom + height > active[i].bottom) bottom = active[i++].top
    active.splice(i, 0, { end, bottom, top: bottom + height })
    if ((frame ?? first) >= end) continue
    rows.push({ cue, bottom })
    font ??= captionFont()
    const draw = (value: string, ink: string, position: string, from: number, to: number) => {
      if (from >= to || (frame ?? first) >= to || (frame !== undefined && frame < from)) return
      const enable = frame === undefined ? `:enable='between(n,${from - first},${to - 1 - first})'` : ''
      filters.push(`drawtext=${font}:expansion=none:text=${literal(value)}:fontsize=${size}:fontcolor=${ink}` +
        `:borderw=${Math.max(1, Math.round(size / 16))}:bordercolor=black:${position}${enable}`)
    }
    if (cue.highlightColor === undefined) {
      draw(text, color, `x=(w-text_w)/2:y=h*0.93-text_h-${bottom}`, start, end)
      continue
    }
    if (!/^#[\da-f]{6}$/i.test(cue.highlightColor)) throw new Error('字幕高亮颜色请用 #RRGGBB')
    for (const { segment, x, baseline, at } of karaokeCells(cue, size)) {
      const position = `x=(w-text_w)/2${x < 0 ? '' : '+'}${x}:y=h*0.93-ascent-${bottom + baseline}`
      const change = Math.min(end, start + at)
      draw(segment, color, position, start, change)
      draw(segment, cue.highlightColor, position, change, end)
    }
  }
  return { filters, rows }
}
