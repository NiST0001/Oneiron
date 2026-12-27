import { access, readFile } from 'node:fs/promises'
import { dirname, extname } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'
import { QQAdapter, qqText } from '../../../../src/main/bots/channels/qq'
import { withQQMedia } from '../../../../src/main/bots/channels/qq-media'

const source = { id: 'm', author: { user_openid: 'u', member_openid: 'member' }, group_openid: 'room' }
const image = { url: '//cdn.invalid/get?file=1', filename: '图片.PNG', content_type: 'application/octet-stream' }
const gif = { url: 'https://cdn.invalid/sticker', content_type: 'image/gif' }

afterEach(() => { vi.unstubAllGlobals() })

it('keeps QQ text, emoji and face markup alongside image and sticker attachments', () => {
  const content = '你好👋 <emoji:14>'
  const event = { ...source, content, attachments: [image, gif] }
  expect(qqText('C2C_MESSAGE_CREATE', event)).toMatchObject({ sender: 'u', text: content, media: [
    { url: 'https://cdn.invalid/get?file=1', name: '图片.PNG', mime: 'image/png' },
    { url: gif.url, mime: 'image/gif' }
  ] })
  expect(qqText('GROUP_MESSAGE_CREATE', event)).toBeUndefined()
  expect(qqText('C2C_MESSAGE_CREATE', { ...source, attachments: [{ filename: 'absent.png' }] })).toBeUndefined()
})

it('keeps nested QQ mentions, mixed text and images without repeating envelope copies', () => {
  const event = { ...source, content: '开头', attachments: [image], msg_elements: [
    { content: '开头', attachments: [image] },
    { msg_elements: [{ content: '<@bot>看看', mentions: [{ member_openid: 'bot', is_you: true }] },
      { attachments: [gif] }, { ark_data: { prompt: '卡片' } }] }
  ] }
  const message = qqText('GROUP_MESSAGE_CREATE', event)
  expect(message?.text).toBe('开头 看看 卡片 [图片] [GIF]')
  expect(message?.media?.map(m => m.mime)).toEqual(['image/png', 'image/gif'])
  expect(qqText('C2C_MESSAGE_CREATE', event)?.text).toBe('开头 <@bot>看看 卡片')
  expect(qqText('GROUP_AT_MESSAGE_CREATE', { ...source, content: '拼起来', msg_elements: [
    { content: '拼' }, { content: '起来' }
  ] })?.text).toBe('拼起来')
})

it('accepts a bare group mention with its reference unless the room is disabled', () => {
  const event = { ...source, content: ' ', message_reference: { message_id: 'previous' } }
  expect(qqText('GROUP_AT_MESSAGE_CREATE', event)).toMatchObject({ text: '[提及机器人]', quoteId: 'previous' })
  expect(qqText('GROUP_AT_MESSAGE_CREATE', event, {
    botId: 'bot', appId: 'app', provider: 'qq', secret: '', rooms: { room: { mode: 'off' } }
  })).toBeUndefined()
})

it('keeps attachment labels alongside text in observed QQ group history', () => {
  const event = { ...source, content: ' 看看 ', attachments: [image, gif] }
  expect(qqText('GROUP_AT_MESSAGE_CREATE', event, {
    botId: 'bot', appId: 'app', provider: 'qq', secret: '', groupMode: 'off', rooms: { room: { mode: 'silent' } }
  })?.text).toBe('看看 [图片] [GIF]')
})

it('accepts attachment-only mentions, preferring QQ decoded WAV and retaining the original order', () => {
  const message = qqText('GROUP_AT_MESSAGE_CREATE', { ...source, content: ' ', attachments: [
    image, gif, { url: '//cdn.invalid/1.silk', voice_wav_url: '//cdn.invalid/wav' },
    { url: '//cdn.invalid/video', content_type: 'video/mp4' },
    { url: 'https://cdn.invalid/document.PDF?signature=x' }
  ] })
  expect(message).toMatchObject({ sender: 'member', conversation: 'room', text: '[图片] [GIF] [语音] [视频] [PDF]' })
  expect(message?.media?.map(item => item.mime)).toEqual(['image/png', 'image/gif', 'audio/wav', 'video/mp4', 'application/pdf'])
  expect(message?.media?.[2]?.url).toBe('https://cdn.invalid/wav')
})

it('streams QQ files only during the callback and removes the temporary directory even on failure', async () => {
  const adapter = new QQAdapter({ botId: 'bot', appId: 'app', provider: 'qq', secret: '' })
  const media = qqText('C2C_MESSAGE_CREATE', { ...source, attachments: [image, gif] })!.media!
  const fetch = vi.fn(async (url: string) => new Response(url))
  vi.stubGlobal('fetch', fetch)
  const { signal } = new AbortController()
  const files = await adapter.withMedia(media, signal, async paths => {
    expect(paths.map(path => extname(path))).toEqual(['.png', '.gif'])
    expect(await Promise.all(paths.map(path => readFile(path, 'utf8')))).toEqual(media.map(item => item.url))
    return paths
  })
  expect(fetch).toHaveBeenCalledWith(gif.url, { signal })
  await expect(access(dirname(files[0]!))).rejects.toMatchObject({ code: 'ENOENT' })
  let directory = ''
  await expect(withQQMedia(media, signal, async paths => {
    directory = dirname(paths[0]!)
    throw new Error('failed turn')
  })).rejects.toThrow('failed turn')
  await expect(access(directory)).rejects.toMatchObject({ code: 'ENOENT' })
})

it('skips the callback for expired attachments and cancelled turns', async () => {
  const media = [{ url: gif.url, name: 'a.gif', mime: 'image/gif' }]
  const fetch = vi.fn(async () => new Response(null, { status: 403 }))
  vi.stubGlobal('fetch', fetch)
  const use = vi.fn(async () => 'ok')
  await expect(withQQMedia(media, new AbortController().signal, use)).rejects.toThrow('Channel media HTTP 403')
  await expect(withQQMedia(media, AbortSignal.abort(), use)).rejects.toMatchObject({ name: 'AbortError' })
  expect(fetch).toHaveBeenCalledTimes(1)
  expect(use).not.toHaveBeenCalled()
})
