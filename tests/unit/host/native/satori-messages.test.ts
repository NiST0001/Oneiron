import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it } from 'vitest'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import type { Account } from '../../../../src/main/bots/channels/adapter'
import { content, parseMessage } from '../../../../src/main/bots/channels/satori/messages'

it('restores the original Satori private channel for a queued text-only message', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-satori-retry-'))
  const journal = new ChannelJournal(root)
  try {
    const message = { id: '1|42|9', kind: 'direct' as const, sender: '42', conversation: '42', channelId: 'private:uid42', text: 'hi' }
    const seq = journal.receive('satori', message)!
    journal.mark(seq, 'pending')
    expect(journal.retry('satori', seq)).toMatchObject(message)
  } finally {
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})

const account: Account = { botId: 'bot', provider: 'satori', appId: '123', secret: '' }
const direct = { id: 1, sn: 1, type: 'message-created', timestamp: 1700000000000,
  login: { sn: 1, platform: 'ntqq', user: { id: '123' } }, user: { id: '456', name: '小明' },
  channel: { type: 1, id: 'private:456' }, message: { id: '1|456|42', content: '你好👋' } }
const group = (content: string) => ({ ...direct, member: { nick: '群名片' }, channel: { type: 0, id: '789' },
  guild: { id: '789' }, message: { id: '2|789|43', content } })

it('uses the NTQQ message id and keeps the direct channel separate from the QQ peer', () => {
  const parsed = parseMessage(direct, { ...account, groupMode: 'off' })
  expect(parsed).toEqual({ kind: 'direct', channelId: 'private:456', id: '1|456|42', sender: '456', conversation: '456',
    nickname: '小明', timestamp: direct.timestamp, text: '你好👋' })
  expect(parseMessage({ ...direct, login: undefined, self_id: '123', platform: 'ntqq' }, account)).toEqual(parsed)
  for (const patch of [{ type: 'message-updated' }, { user: { id: '123' } }, { login: { ...direct.login, platform: 'qq' } },
    { login: { ...direct.login, user: { id: '789' } } }, { message: { content: 'no message id' } }]) {
    expect(parseMessage({ ...direct, ...patch }, account)).toBeUndefined()
  }
})

it('requires a live mention unless the group uses optional replies', () => {
  const event = group('<at id="123" name="Bot"/> 你好<br/><at type="all"/><at id="999"/>')
  expect(parseMessage(event, account)).toEqual({ kind: 'group', channelId: '789', conversation: '789', id: '2|789|43',
    sender: '456', nickname: '群名片', timestamp: direct.timestamp, text: '你好\n@全体成员@999' })
  expect(parseMessage(event, { ...account, groupMode: 'off' })).toBeUndefined()
  for (const markup of ['<at type="all"/>', '<at id="999"/>', '&lt;at id="123"/&gt;', '<quote id="a"><at id="123"/></quote>',
    '<message forward><message><at id="123"/></message></message>']) {
    expect(parseMessage(group(markup), account)).toBeUndefined()
    expect(parseMessage(group(markup), { ...account, groupMode: 'auto' })?.optionalReply).toBe(true)
  }
})

it.each([['<at type="here"/>', '@在线成员'], ['<at role="123"/>', '@123']])(
  'retains non-user mentions in group history without directing a reply: %s', (markup, text) => {
    expect(parseMessage(group(markup), account)).toBeUndefined()
    expect(parseMessage(group(markup), { ...account, groupMode: 'read' })).toMatchObject({ text, optionalReply: true })
  })

it.each(['read', 'auto', 'silent'] as const)('uses %s for the selected room and ignores nested mentions', mode => {
  const bound: Account = { ...account, groupMode: 'off', rooms: { '789': { mode } } }
  const quote = group('<quote id="a&amp;b"><at id="123"/></quote>')
  expect(parseMessage(quote, bound)).toMatchObject({ quoteId: 'a&b', optionalReply: true, text: '[引用消息 a&b]' })
  const ping = parseMessage(group('<at id="123"/>'), bound)
  expect(ping?.text).toBe('[提及机器人]')
  expect(ping?.optionalReply).toBeFalsy()
  expect(parseMessage(group('<message forward><quote id="hidden"/></message>'), bound)?.quoteId).toBeUndefined()
})

it('keeps the quote id, face and remote media in order and decodes XML only once', () => {
  const event = group('<quote id="2|789|40"><img src="https://cdn.invalid/quoted.png"/></quote><at id="123"/>'
    + '<b>A&amp;B&amp;lt;&#x1f600;</b><face id="0" platform="ntqq"/>'
    + '<luckylillia-ntqq:market-face><img src="https://cdn.invalid/face.gif?a=1&amp;b=2"/></luckylillia-ntqq:market-face>'
    + '<img src="file:///local.png"/><img src="https://cdn.invalid/photo" title="a.png"/>'
    + '<audio src="https://cdn.invalid/audio"/><video src="https://cdn.invalid/video"/><file src="https://cdn.invalid/a.pdf"/>')
  const parsed = parseMessage(event, account)
  expect(parsed?.quoteId).toBe('2|789|40')
  expect(parsed?.text).toBe('[引用消息 2|789|40]A&B&lt;😀[表情 0][GIF][图片][语音][视频][PDF]')
  expect(parsed?.media?.map(item => item.mime)).toEqual(['image/gif', 'image/png', 'audio/silk', 'video/mp4', 'application/pdf'])
  expect(parsed?.media?.[0]?.url).toBe('https://cdn.invalid/face.gif?a=1&b=2')
})

it('escapes literal text and reply attributes, encoding only explicit media as data URIs', async () => {
  expect(await content({ text: '<at type="all"/> &amp;', face: 0 }, '2|789|1"&')).toBe(
    '<quote id="2|789|1&quot;&amp;"/>&lt;at type="all"/&gt; &amp;amp;<face id="0" platform="ntqq"/>')
  const dir = await mkdtemp(join(tmpdir(), 'oneiron-satori-'))
  try {
    for (const [kind, ext, tag, mime] of [['image', 'png', 'img', 'image/png'], ['record', 'mp3', 'audio', 'audio/mpeg'],
      ['video', 'mp4', 'video', 'video/mp4']] as const) {
      const file = join(dir, `sample.${ext}`)
      await writeFile(file, Buffer.from([0, 1, 255]))
      expect(await content({ kind, file })).toBe(`<${tag} src="data:${mime};base64,AAH/"/>`)
    }
  } finally {
    await rm(dir, { recursive: true, force: true })
  }
})
