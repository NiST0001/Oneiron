import type { Clip, Sequence } from '../../shared/creation'
import { outputColor } from './color'
import { compositeFilter } from './effects'

const hardware = ['h264_nvenc', 'h264_qsv', 'h264_amf', 'h264_videotoolbox']
const exportCodecs = ['libx264', 'libx265', 'mpeg4', 'prores_ks', ...hardware, 'prores_4444', 'gif', 'webp', 'png_sequence', 'wav']

export function exportSettings(sequence: Sequence, length: number, options: Record<string, unknown>) {
  const { start = 0, end = length, width = sequence.width, height = sequence.height,
    fps = sequence.fps, fpsDen = options.fps === undefined ? sequence.fpsDen : 1, codec = 'libx264', bitrateKbps } = options
  const integer = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value)
  if (!integer(start) || !integer(end) || start < 0 || end <= start || end > length) {
    throw new Error(`导出区间请填写整数帧：0 ≤ 入点 < 出点 ≤ ${length}`)
  }
  if (!integer(width) || !integer(height) || width < 1 || height < 1) throw new Error('导出宽高须为正整数')
  if (!integer(fps) || !integer(fpsDen) || fps < 1 || fpsDen < 1) throw new Error('导出帧率的分子与分母须为正整数')
  if (typeof codec !== 'string' || !exportCodecs.includes(codec)) throw new Error(`导出编码可选：${exportCodecs.join('、')}`)
  if (bitrateKbps !== undefined && (!integer(bitrateKbps) || bitrateKbps < 1)) throw new Error('视频码率须为正整数（kbps）')
  const pngSequence = codec === 'png_sequence'
  const audioOnly = codec === 'wav', animation = codec === 'gif' || codec === 'webp' || pngSequence
  return { start, end, width, height, fps, fpsDen, codec, bitrateKbps, audioOnly, animation, transparent: codec === 'prores_4444' || pngSequence }
}

export function videoEncoding(out: ReturnType<typeof exportSettings>, colorSpace: unknown) {
  const { codec, width, height, bitrateKbps } = out
  if (codec === 'gif') {
    // Generate a palette per frame so a long animation never has to wait in memory for the last frame.
    return { filters: ['split[gif][paletteSrc];[paletteSrc]palettegen=stats_mode=single:reserve_transparent=0[palette];[gif][palette]paletteuse=new=1'],
      args: ['-c:v', 'gif', '-loop', '0', '-f', 'gif'] }
  }
  if (codec === 'webp') return { filters: [], args: ['-c:v', 'libwebp_anim', '-loop', '0', '-f', 'webp'] }
  if (codec === 'png_sequence') return { filters: [], args: ['-c:v', 'png', '-pix_fmt', 'rgba', '-f', 'image2', '-start_number', '1'] }
  if (out.transparent) {
    // colorspace consumes planar YUV without alpha. Carry the straight alpha plane around it.
    const color = outputColor(colorSpace, out, 'yuv444p')
    const filters = color.filters.length ? [`split[rgb][matte];[matte]alphaextract[alpha];[rgb]${color.filters.join(',')}[graded];[graded][alpha]alphamerge`] : []
    return { filters, args: ['-c:v', 'prores_ks', '-profile:v', '4444', '-alpha_bits', '16', '-pix_fmt', 'yuva444p10le', ...color.args, '-f', 'mov'] }
  }
  const accelerated = hardware.includes(codec)
  const odd = width % 2 || height % 2
  const format = codec === 'prores_ks' ? 'yuv422p10le' : odd && codec !== 'mpeg4' && !accelerated ? 'yuv444p' : 'yuv420p'
  const color = outputColor(colorSpace, out, format)
  const rate = bitrateKbps && codec !== 'prores_ks' ? ['-b:v', `${bitrateKbps}k`] : []
  return { filters: color.filters, args: ['-c:v', codec, '-pix_fmt', accelerated ? 'nv12' : format, ...color.args, ...rate] }
}

// The normal overlay already handles straight RGBA. For multiply/screen, first flatten the
// backdrop onto the blend's neutral colour, then restore the top matte before source-over.
export function transparentComposite(clip: Clip, i: number, x: number | string, y: number | string) {
  if (clip.blend !== 'multiply' && clip.blend !== 'screen') return compositeFilter(clip, i, x, y)
  const neutral = clip.blend === 'multiply' ? 255 : 0
  const overlay = 'overlay=format=rgb:alpha=straight:eof_action=pass'
  return `[v${i}]split=4[base${i}][below${i}][blank${i}][solid${i}];`
    + `[solid${i}]lutrgb=r=${neutral}:g=${neutral}:b=${neutral}:a=255[neutral${i}];`
    + `[neutral${i}][below${i}]${overlay},format=gbrp[lower${i}];`
    + `[blank${i}]lutrgb=a=0[clear${i}];[clear${i}][layer${i}]${overlay}:x='(W-w)/2+${x}':y='(H-h)/2+${y}',format=rgba,split[top${i}][mask${i}];`
    + `[mask${i}]alphaextract[alpha${i}];[top${i}]format=gbrp[upper${i}];`
    + `[lower${i}][upper${i}]blend=all_mode=${clip.blend}[mix${i}];[mix${i}][alpha${i}]alphamerge[merged${i}];`
    + `[base${i}][merged${i}]${overlay}[v${i + 1}]`
}
