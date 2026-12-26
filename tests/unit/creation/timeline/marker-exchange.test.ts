import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, onTestFinished } from 'vitest'
import { compose } from '../../../../src/main/creation/compositions'
import { exchange } from '../../../../src/main/creation/exchange'
import type { OpenProject, Sequence } from '../../../../src/shared/creation'

function source(): Sequence {
  const clip = { id: 'a', groupId: 'pair', assetId: 'asset', start: 0, duration: 12, offset: 0 }
  return { id: 'source', name: '镜头', fps: 24, fpsDen: 1, width: 1280, height: 720, sampleRate: 48000, updatedAt: 0,
    tracks: [{ id: 'v', kind: 'video', name: '画面', start: 0, duration: 24, clips: [clip, { ...clip, id: 'b', start: 12 }] }],
    markers: [{ id: 'm', name: '入点', at: 2, color: '#ff0077', note: '切入' }, { id: 'beat', name: '节拍', at: 2 }],
    captions: [{ id: 'cue', start: 2, duration: 14, text: '甲乙丙丁', highlightColor: '#ffaa00',
      words: [0, 2, 5, 10].map((at, i) => ({ at, text: '甲乙丙丁'[i] })) }] }
}

it('round trips stack markers, groups and word highlights on the destination clock', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-markers-'))
  onTestFinished(() => rm(root, { recursive: true, force: true }))
  const seq = source(), file = join(root, 'cut.otio')
  const open: OpenProject = {
    entry: { id: 'p', name: '工程', file: join(root, 'project.oneironproj'), openedAt: 0 },
    project: { id: 'p', name: '工程', version: 1, revision: 1, updatedAt: 0, sequences: [seq], entities: [], types: [], jobs: [],
      assets: [{ id: 'asset', name: 'video.mov', kind: 'video', path: 'assets/video.mov', folder: '', tags: [], updatedAt: 0 }] }
  }
  await exchange(open, 'exchange.export', { sequenceId: seq.id, file })
  const otio = JSON.parse(await readFile(file, 'utf8'))
  expect(otio.tracks.markers[0]).toMatchObject({ OTIO_SCHEMA: 'Marker.2', name: '入点',
    marked_range: { start_time: { value: 2, rate: 24 }, duration: { value: 0 } } })
  seq.fps = 30
  await exchange(open, 'exchange.import', { sequenceId: seq.id, file })
  const movie = open.project.sequences[1]
  expect(movie.markers).toEqual(seq.markers?.map(m => ({ ...m, at: 3 })))
  expect(movie.tracks[0].clips.map(c => c.groupId)).toEqual(['pair', 'pair'])
  expect(movie.captions?.[0]).toMatchObject({ start: 3, duration: 17, highlightColor: '#ffaa00' })
  expect(movie.captions?.[0].words?.map(w => w.at)).toEqual([0, 2, 6, 12])
})

it('keeps lit and unlit words on either side of a trimmed nested caption', () => {
  const seq = source()
  const root: Sequence = { ...seq, id: 'root', fps: 30, tracks: [], captions: [], compositions: [
    { id: 'part', name: '片段', start: 5, duration: 5, cuts: [], angles: [{ id: 'camera', sequenceId: seq.id, offset: 7 }] }
  ] }
  const movie = compose({ id: 'p', name: '工程', version: 1, revision: 1, updatedAt: 0,
    sequences: [seq, root], entities: [], types: [], jobs: [], assets: [] }, root)
  expect(movie.captions?.[0]).toMatchObject({ start: 5, duration: 5, text: '甲乙丙丁', highlightColor: '#ffaa00' })
  expect(movie.captions?.[0].words?.map(w => w.at)).toEqual([0, 0, 2, 5])
  expect(seq.captions?.[0].words?.map(w => w.at)).toEqual([0, 2, 5, 10])
})
