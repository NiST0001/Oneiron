import { mkdir, readdir, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { expect, it } from 'vitest'
import { videoReport } from '../../../../src/main/creation/video-report'
import type { OpenProject, Sequence, Track } from '../../../../src/shared/creation'
import { mediaRoot } from '../fixtures'

function lane(id: string, kind: Track['kind'] = 'video'): Track {
  return { id, kind, name: id, start: 0, duration: 30, clips: [] }
}

async function fixture() {
  const root = await mediaRoot('oneiron-report-')
  const sequence: Sequence = { id: 'first', name: '正片', width: 640, height: 360, fps: 30, fpsDen: 1, sampleRate: 48000,
    tracks: [lane('picture')], updatedAt: 0 }
  const open: OpenProject = {
    entry: { id: 'project', name: '工程', file: join(root, 'example.oneironproj'), openedAt: 0 },
    project: { id: 'project', version: 1, revision: 4, name: '工程', updatedAt: 0, sequences: [sequence], types: [], entities: [], jobs: [],
      assets: ['present', 'missing', 'unused'].map(id => ({ id, name: id, kind: 'image', path: `${id}.png`, tags: [], folder: '', updatedAt: 0 })) }
  }
  await writeFile(join(root, 'present.png'), 'original')
  return { open, sequence, root }
}

it('checks active originals and the union of picture layers in half-open frame ranges', async () => {
  const { open, sequence } = await fixture()
  sequence.tracks[0].clips.push({ id: 'a', assetId: 'present', start: 2, duration: 8, offset: 0 })
  sequence.tracks.push({ ...lane('overlay'), clips: [{ id: 'b', assetId: 'missing', start: 6, duration: 9, offset: 0 }],
    generations: [{ ...lane('draft', 'aiVideo'), start: 18, duration: 12 }] },
  { ...lane('hidden'), hidden: true, clips: [{ id: 'c', assetId: 'unused', start: 0, duration: 30, offset: 0 }] },
  { ...lane('sound', 'audio'), clips: [{ id: 'd', assetId: 'deleted', start: 15, duration: 15, offset: 0 }] })
  const before = structuredClone(open)
  expect(await videoReport(open, sequence, { mode: 'preflight' })).toMatchObject({
    revision: 4, gaps: [{ start: 0, end: 2 }, { start: 15, end: 30 }],
    missing: [{ assetId: 'missing' }, { assetId: 'deleted' }], pending: [{ clipId: 'draft', role: 'undelivered' }]
  })
  expect(await videoReport(open, sequence, { mode: 'preflight', start: 2, end: 6 })).toMatchObject({ missing: [], gaps: [], pending: [] })
  expect(open).toEqual(before)
})

it('reports direct video locations for clips, covers and legacy takes without double-counting the selected version', async () => {
  const { open, sequence } = await fixture()
  sequence.tracks[0].clips.push({ id: 'a', assetId: 'present', start: 2, duration: 8, offset: 0 })
  open.project.sequences.push({ ...sequence, id: 'second', coverId: 'present', tracks: [
    { ...lane('take', 'aiVideo'), selectedId: 'present', versions: ['present', 'missing'], hidden: true }
  ] })
  expect(await videoReport(open, sequence, { mode: 'usage', assetId: 'present' })).toMatchObject({ assets: [
    { assetId: 'present', locations: [{ sequenceId: 'first', role: 'clip', start: 2, end: 10 },
      { sequenceId: 'second', role: 'cover' }, { sequenceId: 'second', role: 'selected', clipId: 'take' }] }
  ] })
})

it('only reads Cache and totals nested files by top-level folder', async () => {
  const { open, sequence, root } = await fixture()
  expect(await videoReport(open, sequence, { mode: 'cache' })).toMatchObject({ bytes: 0, files: 0, folders: [] })
  expect(await readdir(root)).toEqual(['present.png'])
  const file = join(root, 'Cache', 'Monitor', 'clips', 'sample.png')
  await mkdir(dirname(file), { recursive: true })
  await writeFile(file, '123')
  await writeFile(join(root, 'Cache', 'frame.png'), '1')
  expect(await videoReport(open, sequence, { mode: 'cache' })).toMatchObject({ bytes: 4, files: 2, folders: [
    { folder: 'Monitor', files: 1, bytes: 3 }, { folder: '.', files: 1, bytes: 1 }
  ] })
})
