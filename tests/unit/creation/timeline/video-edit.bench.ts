// Offline: node_modules/.bin/jiti tests/unit/creation/timeline/video-edit.bench.ts
// Time one workspace transaction, including project/history I/O. Fixture creation,
// verification and undo are outside the clock. No media decoding or provider.
import assert from 'node:assert/strict'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { CreationWorkspace } from '../../../../src/main/creation/workspace'
import type { CreationCommand, OpenProject } from '../../../../src/shared/creation'

const lanes = 8, perLane = 250, count = 24, samples = 5
const sequence = {
  id: 'cut', name: '正片', width: 1920, height: 1080, fps: 25, fpsDen: 1, sampleRate: 48000,
  tracks: Array.from({ length: lanes }, (_, lane) => ({
    id: `v${lane}`, kind: 'video', name: `画面 ${lane}`,
    clips: Array.from({ length: perLane }, (_, i) => ({
      id: `${lane}-${i}`, assetId: 'still', start: i * 100, duration: 100, offset: 0
    }))
  }))
}

const targets = Array.from({ length: count }, (_, i) => ({ lane: i % lanes, index: (i * 73) % perLane }))
const actions = ['markers.set', 'keyframes.set', 'clips.setAttributes'] as const
function batch(action: typeof actions[number]): CreationCommand[] {
  return targets.map(({ lane, index }, i) => {
    const clipId = `${lane}-${index}`
    const params = action === 'markers.set' ? { id: `m${i}`, at: i * 100, name: `切点 ${i}` }
      : action === 'keyframes.set' ? { clipId, property: 'x', at: 50, value: i + 1 }
        : { clipId, values: { opacity: 0.5 } }
    return { op: 'video.edit', args: { sequenceId: sequence.id, action, ...params } }
  })
}

async function run(root: string) {
  const workspace = new CreationWorkspace(join(root, 'profile'), undefined, () => 0)
  const call = async (op: string, args: Record<string, unknown>) =>
    await workspace.run({ op, args }, () => {}) as OpenProject
  const { entry, project } = await call('create', { directory: root, name: 'benchmark' })
  project.assets.push({ id: 'still', kind: 'image', name: 'still', path: 'assets/still.png', folder: '', tags: [], updatedAt: 1 })
  await writeFile(entry.file, JSON.stringify(project))
  const projectId = project.id
  const initial = await call('sequences.save', { projectId, revision: project.revision, sequence })
  let revision = initial.project.revision
  console.log({ node: process.version, lanes, perLane, edits: count, samples })
  for (const action of actions) {
    const edits = batch(action), times: number[] = []
    for (let i = 0; i <= samples; i++) {
      const start = performance.now()
      const result = await call('batch', { projectId, revision, edits })
      const elapsed = performance.now() - start
      assert.equal(result.project.revision, revision + 1)
      const cut = result.project.sequences[0]
      targets.forEach(({ lane, index }, j) => {
        const clip = cut.tracks[lane].clips[index]
        if (action === 'markers.set') assert.equal(cut.markers?.[j]?.id, `m${j}`)
        else if (action === 'keyframes.set') assert.equal(clip.animation?.x?.[0].value, j + 1)
        else assert.equal(clip.opacity, 0.5)
      })
      const undone = await call('undo', { projectId, revision: result.project.revision })
      assert.deepEqual(undone.project.sequences, initial.project.sequences)
      revision = undone.project.revision
      if (i > 0) times.push(Math.round(elapsed * 100) / 100)
    }
    console.log(action, { ms: times, medianMs: [...times].sort((a, b) => a - b)[Math.floor(samples / 2)] })
  }
}

const root = await mkdtemp(join(tmpdir(), 'oneiron-video-bench-'))
try { await run(root) } finally { await rm(root, { recursive: true, force: true }) }
