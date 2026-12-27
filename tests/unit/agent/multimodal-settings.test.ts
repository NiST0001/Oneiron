import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { createNativePreferencesDomain } from '../../../src/host/native/business/preferences'
import { createNativeBusinessService } from '../../../src/host/native/business/registry'
import { readMultimodal } from '../../../src/main/multimodal/settings'

const defaults = { preferNative: true, autoConvert: true, provider: '', model: '', frames: 6, pdfPages: 10 }
const roots: string[] = []
afterEach(async () => { await Promise.all(roots.splice(0).map(root => rm(root, { recursive: true, force: true }))) })

async function fixture() {
  const profile = await mkdtemp(join(tmpdir(), 'oneiron-multimodal-'))
  roots.push(profile)
  const domain = createNativePreferencesDomain({
    display: { read: vi.fn(), patchPreferences: vi.fn() }, setTheme: vi.fn(), captureExisting: () => null,
    about: { version: 'app', sdkVersion: 'sdk', nodeVersion: 'node', profileDir: profile, agentDir: '/agent', releaseNotes: [] },
    diagnostics: () => []
  })
  const service = createNativeBusinessService({ domains: [domain], ownerId: 1, assertCurrent() {}, assertTarget() {} })
  let revision = 0
  const request = async (operation: string, args: unknown = {}) => service.request(JSON.stringify({
    domain: 'preferences', operation, args, target: null, intentRevision: ++revision
  }))
  return { profile, request, service }
}

it('round-trips multimodal preferences through the native domain and the runtime reader', async () => {
  const { profile, request, service } = await fixture()
  expect((await request('read')).payload).toMatchObject({ multimodal: defaults })
  const next = { preferNative: false, autoConvert: false, provider: 'p', model: 'm', frames: 32, pdfPages: 100 }
  expect((await request('multimodal.set', { ...next, provider: ' p ', model: ' m ' })).payload).toEqual(next)
  expect(await readMultimodal(profile)).toEqual(next)
  expect((await request('read')).payload).toMatchObject({ multimodal: next })
  await service.shutdown()
})

it('rejects invalid fields and preserves unreadable settings without losing other preferences', async () => {
  const { profile, request, service } = await fixture()
  for (const patch of [{ frames: 0 }, { frames: 33 }, { pdfPages: 101 }, { pdfPages: 1.5 }, { provider: 'p' }, { autoConvert: 'false' }]) {
    await expect(request('multimodal.set', { ...defaults, ...patch })).rejects.toThrow()
  }
  const file = join(profile, 'oneiron-multimodal.json')
  await writeFile(file, '{')
  expect((await request('read')).payload).toMatchObject({ multimodal: { error: true }, speech: { recognition: 'ffmpeg' } })
  await expect(request('multimodal.set', defaults)).rejects.toThrow()
  expect(await readFile(file, 'utf8')).toBe('{')
  await service.shutdown()
})
