import { existsSync } from 'node:fs'
import { readdir, readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import type { CreationActor, OpenProject } from '../../../../src/shared/creation'
import { exec, ffprobe, hasMediaTools, media, mediaRoot } from '../fixtures'

const local = it.runIf(hasMediaTools)

async function fixture() {
  const root = await mediaRoot('oneiron-export-formats-')
  const file = (name: string) => join(root, name)
  const workspace = new CreationWorkspace(file('profile'))
  const guard = () => {}
  const actor: CreationActor = { kind: 'session', id: 'editor', name: '剪辑' }
  const window = async (op: string, args: Record<string, unknown>) => await workspace.run({ op, args }, guard) as OpenProject
  const { project } = await window('create', { directory: root, name: '交付' })
  const projectId = project.id
  await window('grants.set', { projectId, grants: [actor] })
  const progress = vi.fn()
  async function prepare(paths: string[]) {
    const { project: imported } = await window('assets.import', { projectId, revision: project.revision, paths })
    const tracks = imported.assets.map(({ id, kind }, i) => ({ id: `track${i}`, kind, solo: kind === 'audio' && i === 0,
      clips: [{ id: `clip${i}`, assetId: id, start: 0, duration: 4, offset: 0 }] }))
    const sequence = { id: 's', name: '短片', width: 64, height: 48, fps: 10, fpsDen: 1, sampleRate: 48000, tracks }
    const { project: saved } = await window('sequences.save', { projectId, revision: imported.revision, sequence })
    const scope = { projectId, revision: saved.revision }
    return (outputs: Record<string, unknown>[] | Record<string, unknown>) => workspace.run(Array.isArray(outputs)
      ? { op: 'render.batch', args: { ...scope, outputs: outputs.map(output => ({ sequenceId: 's', ...output })) } }
      : { op: 'render', args: { ...scope, sequenceId: 's', ...outputs } }, guard, actor, progress)
  }
  return { file, prepare, progress }
}

async function streams(file: string) {
  const { stdout } = await exec(ffprobe, ['-v', 'error', '-show_streams', '-of', 'json', file])
  return JSON.parse(stdout).streams
}

local('授权会话批量导出 GIF、动态 WebP 和带透明边的 ProRes 4444', async () => {
  const { file, prepare, progress } = await fixture()
  const source = file('cut.mkv'), gif = file('cut.gif'), webp = file('cut.webp'), mov = file('cut.mov')
  await media('-f', 'lavfi', '-i', "color=red:s=48x48:r=10:d=0.4,drawbox=w=iw:h=ih:c=blue:t=fill:enable='gte(n,2)'", '-c:v', 'ffv1', source)
  const batch = await prepare([source])
  await expect(batch([{ codec: 'gif', file: gif }, { codec: 'webp', file: webp }, { codec: 'prores_4444', file: mov }]))
    .resolves.toMatchObject({ notice: '已导出 3 项' })
  expect(progress.mock.calls).toEqual([[1, 3], [2, 3], [3, 3]])

  expect(await streams(gif)).toMatchObject([{ codec_name: 'gif', width: 64, height: 48 }])
  const frames = await media('-i', gif, '-vf', 'crop=1:1:32:24,format=rgb24', '-fps_mode', 'passthrough', '-f', 'rawvideo', '-')
  expect(frames).toHaveLength(4 * 3)
  expect(frames[0]).toBeGreaterThan(200)
  expect(frames[11]).toBeGreaterThan(200)

  // Older FFmpeg builds decode still WebP only. Read the animation canvas and frame chunks directly.
  const data = await readFile(webp)
  expect(data.toString('ascii', 8, 16)).toBe('WEBPVP8X')
  expect([data.readUIntLE(24, 3) + 1, data.readUIntLE(27, 3) + 1]).toEqual([64, 48])
  const chunks: string[] = []
  for (let pos = 12; pos < data.length;) {
    chunks.push(data.toString('ascii', pos, pos + 4))
    const size = data.readUInt32LE(pos + 4)
    pos += 8 + size + (size % 2)
  }
  expect(chunks).toContain('ANIM')
  expect(chunks.filter(chunk => chunk === 'ANMF').length).toBeGreaterThanOrEqual(2)

  expect(await streams(mov)).toMatchObject([{ codec_name: 'prores', profile: '4444', width: 64, height: 48, pix_fmt: expect.stringMatching(/^yuva444p/) }])
  const alpha = await media('-i', mov, '-vf', 'alphaextract,format=gray', '-frames:v', '1', '-f', 'rawvideo', '-')
  expect(alpha[24 * 64]).toBeLessThan(5)
  expect(alpha[24 * 64 + 32]).toBeGreaterThan(250)
})

local('PNG 序列按区间从 1 编号，保留透明边和帧进度，拒绝复用已有目录', async () => {
  const { file, prepare, progress } = await fixture()
  const source = file('cut.mkv'), directory = file('100% 画面')
  await media('-f', 'lavfi', '-i', "color=red:s=48x48:r=10:d=0.4,drawbox=w=iw:h=ih:c=blue:t=fill:enable='gte(n,2)'", '-c:v', 'ffv1', source)
  const render = await prepare([source])
  const output = { codec: 'png_sequence', file: directory, start: 1, end: 3 }
  await expect(render({ ...output, file: 'relative' })).rejects.toThrow(/绝对路径/)
  await render(output)
  expect(progress).toHaveBeenCalledWith(0, 2)
  expect(progress).toHaveBeenLastCalledWith(2, 2)
  expect((await readdir(directory)).sort()).toEqual(['frame-000001.png', 'frame-000002.png'])
  const first = join(directory, 'frame-000001.png')
  await expect(render([{ ...output, start: 2 }])).rejects.toThrow(/第 1 项失败：.*EEXIST/)
  for (const [index, path] of [first, join(directory, 'frame-000002.png')].entries()) {
    const pixels = await media('-i', path, '-pix_fmt', 'rgba', '-f', 'rawvideo', '-')
    expect(pixels[3]).toBe(0)
    const center = (24 * 64 + 32) * 4
    expect(pixels[center + 3]).toBe(255)
    expect(pixels[center + index * 2]).toBeGreaterThan(200)
  }
})

local('WAV 分轨按指定音轨和帧区间交付，批次中途失败保留已完成文件并停止后续项', async () => {
  const { file, prepare, progress } = await fixture()
  const left = file('left.wav'), right = file('right.wav')
  await media('-f', 'lavfi', '-i', 'sine=f=440:r=48000:d=0.4', '-af', 'pan=stereo|c0=c0|c1=0*c0', left,
    '-af', 'pan=stereo|c0=0*c0|c1=c0', right)
  const batch = await prepare([left, right])
  const stem = (audioTrackId: string) => ({ codec: 'wav', audioTrackId, start: 1, end: 3, file: file(`${audioTrackId}.wav`) })
  const first = stem('track1'), bad = stem('missing'), last = stem('track0')
  await expect(batch([first, bad, last])).rejects.toThrow(/已导出 1 项，第 2 项失败：.*音轨/)
  expect(progress.mock.calls).toEqual([[1, 3]])
  expect(existsSync(bad.file)).toBe(false)
  expect(existsSync(last.file)).toBe(false)
  expect(await streams(first.file)).toMatchObject([{ codec_name: 'pcm_s24le', sample_rate: '48000', channels: 2 }])
  const pcm = await media('-i', first.file, '-f', 's16le', '-')
  expect(pcm).toHaveLength(9600 * 4)
  const peaks = [0, 0]
  for (let i = 0; i < pcm.length; i += 2) {
    const channel = (i / 2) % 2
    peaks[channel] = Math.max(peaks[channel], Math.abs(pcm.readInt16LE(i)))
  }
  expect(peaks[0]).toBeLessThan(5)
  expect(peaks[1]).toBeGreaterThan(1000)
})
