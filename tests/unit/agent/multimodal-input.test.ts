import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import type { Api, Model } from '@earendil-works/pi-ai'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { prepareDesktopMedia, routeMedia } from '../../../src/main/multimodal/input'
import * as conversion from '../../../src/main/multimodal/convert'
import { NativeMedia } from '../../../src/main/multimodal/runtime'
import { ChannelJournal } from '../../../src/main/bots/channels/journal'

let profile: string
const signal = new AbortController().signal
const gemini = { provider: 'google', api: 'google-generative-ai', id: 'gemini-2.5-pro', input: ['text', 'image'] } as Model<Api>
const part = (mimeType: string) => ({ type: 'image' as const, mimeType, data: 'AQID' })
const settings = (value: object) => writeFile(join(profile, 'oneiron-multimodal.json'), JSON.stringify(value))
beforeEach(async () => { profile = await mkdtemp(join(tmpdir(), 'oneiron-mm-')) })
afterEach(async () => { await rm(profile, { recursive: true, force: true }) })

it('keeps Google originals only in the matching turn, including tool continuations', async () => {
  const files = ['video/mp4', 'audio/wav', 'application/pdf'].map(part)
  const input = await prepareDesktopMedia(profile, '看一下', [part('image/png'), ...files], { provider: 'google', modelId: gemini.id })
  const media = await routeMedia(profile, input, gemini, {} as any, signal, vi.fn())
  expect(media.images).toEqual([part('image/png')])
  expect(media.native).toEqual(files)
  const store = new NativeMedia()
  const text = store.attach(media.text, files)
  const request = () => ({ contents: [{ role: 'user', parts: [{ text: 'previous' }] },
    { role: 'user', parts: [{ text }] }, { role: 'user', parts: [{ functionResponse: {} }] }] })
  for (let i = 0; i < 2; i++) {
    const body = request()
    store.apply(body)
    expect(body.contents.map(c => c.parts.length)).toEqual([1, 4, 1])
    expect(body.contents[1]!.parts.slice(1)).toEqual(files.map(({ data, mimeType }) => ({ inlineData: { data, mimeType } })))
  }
  store.settle()
  expect(store.apply(request())).toBeUndefined()
  const prompt = store.attach('本轮', files)
  expect(store.take(prompt)).toEqual({ text: '本轮', files })
  expect(store.take(prompt).files).toBeUndefined()
})

it('uses one metered helper request for a text model and omits chat text from it', async () => {
  await settings({ provider: 'vision', model: 'id' })
  const meter = vi.fn()
  const streamSimple = vi.fn(() => ({ result: async () => ({
    content: [{ type: 'text', text: '两只猫' }], provider: 'vision', model: 'id', usage: {}, stopReason: 'stop'
  }) }))
  const registry = { find: vi.fn(() => ({ input: ['image'] })), streamSimple }
  const input = { text: 'private', images: [part('image/png'), part('image/jpeg')] }
  const result = await routeMedia(profile, input, { ...gemini, input: ['text'] }, registry as any, signal, meter, true)
  expect(result.images).toEqual([])
  expect(result.pictures).toEqual(input.images)
  const store = new NativeMedia()
  const prompt = store.attach(result.text, result.native, result.pictures)
  expect(store.take(prompt).pictures).toEqual(input.images)
  expect(store.take(prompt).pictures).toBeUndefined()
  expect(result.text).toContain('两只猫')
  expect(JSON.stringify(streamSimple.mock.calls)).not.toContain('private')
  expect(meter).toHaveBeenCalledOnce()
  expect((await routeMedia(profile, input, gemini, registry as any, signal, meter)).images).toEqual(input.images)
  expect(streamSimple).toHaveBeenCalledOnce()
})

it('routes pictures straight to visual thinking when perception is text-only without a helper', async () => {
  const input = { text: '看图', images: [part('image/png')] }
  const result = await routeMedia(profile, input, { ...gemini, input: ['text'] }, {} as any, signal, vi.fn(), true)
  expect(result.images).toEqual([])
  expect(result.pictures).toEqual(input.images)
  expect(result.text).toContain('思考直接查看')
})

it('keeps native files out of picture numbering and traces each frame to its attachment', async () => {
  const files = ['audio/wav', 'image/png', 'image/gif', 'image/jpeg'].map(part)
  const frames = [part('image/png'), part('image/png')]
  const mock = vi.spyOn(conversion, 'convertMedia').mockResolvedValue({ text: '', images: frames })
  try {
    const media = await routeMedia(profile, { text: '', images: files }, gemini, {} as any, signal, vi.fn(), true)
    expect(media.imageSources).toEqual([1, 2, 2, 3])
    expect(media.nativeSources).toEqual([0])
    expect(media.text).toContain('画面 2–3')
    expect(media.pictures).toBe(media.images)
    expect(mock).toHaveBeenCalledOnce()
  } finally { mock.mockRestore() }
})

it('rejects unsupported input without auto conversion and keeps API identities separate', async () => {
  await settings({ autoConvert: false })
  const input = { text: '', images: [part('video/mp4')] }
  await expect(routeMedia(profile, input, { ...gemini, api: 'openai-responses' }, {} as any, signal, vi.fn())).rejects.toThrow('自动转换')
  await expect(prepareDesktopMedia(profile, '', input.images)).rejects.toThrow('自动转换')
})

it('retains queued QQ media until dispatch and excludes URLs from history exports', async () => {
  let journal = new ChannelJournal(profile)
  const account = JSON.stringify(['a', 'qq', '1'])
  const media = [{ url: 'https://cdn.invalid/pending', name: '123.jpg', mime: 'image/jpeg' }]
  try {
    const seq = journal.receive(account, { media, kind: 'direct', sender: 'u', conversation: 'u', text: '[图片]', id: 'id' })!
    journal.close()
    journal = new ChannelJournal(profile)
    expect(journal.retry(account, seq).media).toEqual(media)
    journal.mark(seq, 'running')
    journal.mark(seq, 'sent', '', 'ok')
    const file = await journal.export(account, profile)
    expect(await readFile(file, 'utf8')).not.toContain('cdn.invalid')
  } finally { journal.close() }
})
