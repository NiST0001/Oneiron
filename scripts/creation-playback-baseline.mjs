// Generate synthetic media and live plans for the ignored Rust playback baseline.
// Usage: node scripts/creation-playback-baseline.mjs [--dir /tmp/oneiron-playback-baseline] [--run]
import { execFile } from 'node:child_process'
import { existsSync } from 'node:fs'
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { build } from 'esbuild'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const dirIndex = args.indexOf('--dir')
const dir = resolve(dirIndex >= 0 ? args[dirIndex + 1] : '/tmp/oneiron-playback-baseline')
const run = args.includes('--run')
const ffmpeg = process.env.ONEIRON_CREATION_FFMPEG || '/usr/bin/ffmpeg'
const runFile = promisify(execFile)

async function ffm(...input) {
  await runFile(ffmpeg, ['-nostdin', '-v', 'error', '-y', ...input], { encoding: 'buffer' })
}
const bt709 = ['-bsf:v', 'h264_metadata=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1:video_full_range_flag=0']
const hevc709 = ['-bsf:v', 'hevc_metadata=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1:video_full_range_flag=0']

if (!existsSync(ffmpeg)) throw new Error(`missing ffmpeg: ${ffmpeg}`)
await mkdir(dir, { recursive: true })
await ffm('-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=60:duration=4',
  '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000:duration=4',
  '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '28', '-pix_fmt', 'yuv420p', '-g', '60', ...bt709,
  '-c:a', 'aac', '-b:a', '128k', '-shortest', join(dir, 'h264-1080p60.mp4'))
await ffm('-f', 'lavfi', '-i', 'testsrc2=size=3840x2160:rate=30:duration=3',
  '-c:v', 'libx264', '-preset', 'ultrafast', '-crf', '28', '-pix_fmt', 'yuv420p', '-g', '30', ...bt709,
  '-an', join(dir, 'h264-2160p30.mp4'))
await ffm('-f', 'lavfi', '-i', 'testsrc2=size=3840x2160:rate=30:duration=3',
  '-c:v', 'libx265', '-preset', 'ultrafast', '-crf', '30', '-pix_fmt', 'yuv420p', '-g', '30', '-tag:v', 'hvc1',
  '-x265-params', 'log-level=error', ...hevc709, '-an', join(dir, 'hevc-2160p30.mp4'))
await ffm('-f', 'lavfi', '-i', 'testsrc=size=96x64:rate=30000/1001:duration=3.2032',
  '-f', 'lavfi', '-i', 'sine=frequency=550:sample_rate=48000:duration=3.2032',
  '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '20', '-pix_fmt', 'yuv420p', '-g', '30', '-bf', '2', ...bt709,
  '-frames:v', '96', '-c:a', 'aac', '-b:a', '96k', join(dir, 'seek-96.mp4'))

const planSource = `
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { livePlan } from './src/main/creation/render.ts'
const dir = process.argv[2]
function open(seq, assets) {
  return { entry: { id: 'p', name: 'baseline', file: join(dir, 'baseline.oneironproj'), openedAt: 1 },
    project: { id: 'p', name: 'baseline', version: 1, revision: 1, updatedAt: 1, types: [], entities: [], jobs: [],
      sequences: [seq], assets } }
}
function asset(id, file, width, height, audio, fps) {
  return { id, name: id, kind: 'video', path: file, width, height, duration: 100, audioStreams: audio ? 1 : 0,
    fps, color: { primaries: 'bt709', transfer: 'bt709', matrix: 'bt709', range: 'tv' }, folder: '', tags: [], updatedAt: 1 }
}
function seq(id, width, height, fps, duration) {
  return { id, name: id, width, height, fps, fpsDen: 1, sampleRate: 48000, updatedAt: 1, tracks: [] }
}
function track(id, kind, assetId, duration) {
  const clip = { id: id + '-clip', start: 0, duration, offset: 0, assetId }
  return { id, name: '', kind, start: 0, duration, clips: [clip] }
}
const out = {}
const t0 = process.hrtime.bigint()
{
  const a = asset('a', 'h264-1080p60.mp4', 1920, 1080, true, 60)
  const s = seq('s', 1920, 1080, 60, 240)
  s.tracks = [track('v', 'video', a.id, 240), track('a', 'audio', a.id, 240)]
  out['1080p60-single'] = { fps: 60, duration: 4, live: livePlan(open(s, [a]), 's') }
}
{
  const a = asset('a', 'h264-2160p30.mp4', 3840, 2160, false, 30)
  const s = seq('s', 3840, 2160, 30, 90)
  s.tracks = [track('v', 'video', a.id, 90)]
  out['2160p30-h264-single'] = { fps: 30, duration: 3, live: livePlan(open(s, [a]), 's') }
}
{
  const a = asset('a', 'hevc-2160p30.mp4', 3840, 2160, false, 30)
  const s = seq('s', 3840, 2160, 30, 90)
  s.tracks = [track('v', 'video', a.id, 90)]
  out['2160p30-hevc-single'] = { fps: 30, duration: 3, live: livePlan(open(s, [a]), 's') }
}
{
  const a = asset('a', 'h264-1080p60.mp4', 1920, 1080, true, 60)
  const s = seq('src', 1920, 1080, 30, 120)
  s.tracks = [track('v', 'video', a.id, 120), track('a', 'audio', a.id, 120)]
  const master = seq('master', 1920, 1080, 30, 120)
  master.compositions = [{ id: 'take', name: 'three angles', start: 0, duration: 120,
    angles: ['A', 'B', 'C'].map((id, i) => ({ id, sequenceId: 'src', offset: i })), cuts: [{ at: 0, angleId: 'A' }] }]
  const o = open(s, [a])
  o.project.sequences.push(master)
  out['1080p30-multicam'] = { fps: 30, duration: 4, live: livePlan(o, 'master', 'take') }
}
const recipeUs = Number(process.hrtime.bigint() - t0) / 1000
writeFileSync(join(dir, 'live-plans.json'), JSON.stringify({ recipeUsForFour: recipeUs, plans: out }, null, 2))
`
const bundled = join(tmpdir(), `oneiron-playback-plans-${process.pid}.mjs`)
await build({ stdin: { contents: planSource, resolveDir: root, loader: 'ts' }, bundle: true, platform: 'node', format: 'esm', outfile: bundled })
await runFile(process.execPath, [bundled, dir], { encoding: 'utf8' })
await rm(bundled, { force: true })
const plans = JSON.parse(await readFile(join(dir, 'live-plans.json'), 'utf8')).plans
const manifest = {
  fixtures: [
    { label: '1080p60-h264', path: 'h264-1080p60.mp4', width: 1920, height: 1080, fps: 60, duration: 4, frames: 240, hasAudio: true, seekFrames: [15, 120, 225] },
    { label: '2160p30-h264', path: 'h264-2160p30.mp4', width: 3840, height: 2160, fps: 30, duration: 3, frames: 90, hasAudio: false, seekFrames: [10, 45, 80] },
    { label: '2160p30-hevc', path: 'hevc-2160p30.mp4', width: 3840, height: 2160, fps: 30, duration: 3, frames: 90, hasAudio: false, seekFrames: [10, 45, 80] },
  ],
  livePlans: Object.entries(plans).map(([label, value]) => ({ label, width: value.live.width, height: value.live.height,
    fps: value.fps, duration: value.duration, live: value.live })),
}
await writeFile(join(dir, 'manifest.json'), JSON.stringify(manifest, null, 2))
console.log(`generated fixtures and manifest in ${dir}`)
if (run) {
  const cargo = ['test', '--offline', '--locked', '--manifest-path', join(root, 'native/gpui/Cargo.toml'), '--bin', 'oneiron',
    'creation::video::playback::baseline::creation_playback_baseline', '--', '--ignored', '--exact', '--nocapture']
  await new Promise((accept, reject) => {
    const child = execFile('cargo', cargo, { env: { ...process.env, ONEIRON_PLAYBACK_BASELINE_DIR: dir }, maxBuffer: 16 * 1024 * 1024 })
    child.stdout?.pipe(process.stdout)
    child.stderr?.pipe(process.stderr)
    child.on('exit', code => code === 0 ? accept() : reject(new Error(`cargo test exited ${code}`)))
  })
}
