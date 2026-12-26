import { expect, it } from 'vitest'
import { livePlan } from '../../../../src/main/creation/render'
import type { Clip, OpenProject } from '../../../../src/shared/creation'
import { exec, ffmpeg, hasFFmpeg } from '../fixtures'

const inputs = ['testsrc=s=96x64:r=24000/1001:d=1', 'color=blue@0.5:s=41x23:r=24000/1001:d=1,format=rgba',
  'testsrc2=s=32x24:r=24000/1001:d=1']

function project(): OpenProject {
  const clips: Clip[] = [
    { id: 'base', assetId: '0', offset: 0, start: 0, duration: 12 },
    { id: 'still', assetId: '1', offset: 0, start: 2, duration: 6, x: 12, y: -8, scale: 0.6, opacity: 0.8 },
    { id: 'top', assetId: '2', offset: 0, start: 4, duration: 6, x: -19, y: 4, opacity: 0.55, scale: 0.45,
      effects: [{ kind: 'blur', value: 2 }] }
  ]
  return {
    entry: { id: 'p', name: '', file: 'p.oneironproj', openedAt: 1 },
    project: { id: 'p', name: '', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [],
      assets: inputs.map((_, i) => ({ id: String(i), name: '', path: `${i}.mkv`, kind: i === 1 ? 'image' : 'video',
        tags: [], folder: '', updatedAt: 1 })),
      sequences: [{ id: 's', name: '', width: 96, height: 64, fps: 24000, fpsDen: 1001, sampleRate: 48000, updatedAt: 1,
        tracks: clips.reverse().map(c => ({ id: c.id, name: '', kind: 'video', start: c.start, duration: c.duration, clips: [c] })) }] }
  }
}

it('仅向重叠的固定图层附加 Vulkan 配方，保留普通配方、时钟与预览信息', () => {
  const open = project(), tracks = open.project.sequences[0].tracks
  const plan = (start = 0) => livePlan(open, 's', undefined, start, 960, true)
  const cpu = livePlan(open, 's')
  expect(cpu.video).not.toHaveProperty('gpuGraph')
  expect(plan()).toMatchObject(cpu)
  expect(plan().video.gpuGraph?.match(/overlay_vulkan/g)).toHaveLength(3)
  expect(plan().video.gpuGraph).toContain('gblur=sigma=2')
  expect(plan(10)).toEqual(livePlan(open, 's', undefined, 10))
  const clip = tracks[0].clips[0]
  clip.blend = 'screen'
  expect(plan().video.gpuGraph).toBeUndefined()
  delete clip.blend
  clip.animation = { x: [{ at: 0, value: 4 }, { at: 1, value: 5 }] }
  expect(plan().video.gpuGraph).toBeUndefined()
  delete clip.animation
  tracks[2].hidden = true
  clip.start = 8
  expect(plan().video.gpuGraph).toBeUndefined()
})

it.runIf(hasFFmpeg)('Vulkan 三层画面与原配方按绝对帧对齐，透明预留和结束帧保持底层', async ctx => {
  const device = ['-init_hw_device', 'vulkan=vk', '-filter_hw_device', 'vk']
  const available = await exec(ffmpeg, ['-v', 'error', ...device, '-f', 'lavfi', '-i', 'color=s=16x16,format=rgba',
    '-filter_complex', 'hwupload,split[a][b];[a][b]overlay_vulkan,hwdownload,format=rgba', '-frames:v', '1', '-f', 'null', '-'])
    .catch(() => undefined)
  if (!available) return ctx.skip()
  async function frames(graph: string, gpu: boolean) {
    const { stdout, stderr } = await exec(ffmpeg, ['-hide_banner', '-nostdin', ...(gpu ? device : []),
      ...inputs.flatMap(input => ['-f', 'lavfi', '-i', input]), '-filter_complex', `${graph},showinfo[out]`,
      '-map', '[out]', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-'], { encoding: 'buffer' })
    return { pixels: stdout, pts: Array.from(stderr.toString().matchAll(/ pts:\s*(\d+) /g), m => Number(m[1])) }
  }
  for (const start of [0, 5]) {
    const { video } = livePlan(project(), 's', undefined, start, 96, true)
    const cpu = await frames(video.graph, false), gpu = await frames(video.gpuGraph!, true)
    expect(gpu.pts).toEqual(Array.from({ length: 12 - start }, (_, i) => start + i))
    expect(gpu.pts).toEqual(cpu.pts)
    expect(gpu.pixels.length).toBe(cpu.pixels.length)
    expect(gpu.pixels.every((v, i) => Math.abs(v - cpu.pixels[i]) <= 2)).toBe(true)
  }
})
