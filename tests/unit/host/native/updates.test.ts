import { afterEach, expect, it, vi } from 'vitest'
import { checkForUpdate } from '../../../../src/host/native/business/updates'

afterEach(() => { vi.unstubAllGlobals() })

it('checks the latest GitHub release and compares numeric Oneiron versions', async () => {
  const request = vi.fn(async () => Response.json({ tag_name: 'v0.2.100' }))
  vi.stubGlobal('fetch', request)
  expect(await checkForUpdate('0.2.99')).toEqual({ latest: '0.2.100', available: true })
  expect(request).toHaveBeenCalledWith('https://api.github.com/repos/NiST0001/Pion/releases/latest', expect.anything())
  expect((await checkForUpdate('0.2.100')).available).toBe(false)
  expect((await checkForUpdate('0.3.0')).available).toBe(false)
  expect((await checkForUpdate('0.2.100-rc.1')).available).toBe(true)
})

it('keeps unavailable or invalid release data distinct from an up-to-date result', async () => {
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(new Response(null, { status: 403 }))
    .mockResolvedValueOnce(Response.json({ tag_name: 'nightly' })))
  await expect(checkForUpdate('0.2.99')).rejects.toThrow('403')
  await expect(checkForUpdate('0.2.99')).rejects.toThrow('Invalid Oneiron release version')
})
