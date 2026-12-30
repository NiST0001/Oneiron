import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import type { ChannelPictureRequest } from '../../../../src/shared/bots'
import type { Account, IncomingText, Outgoing, TextAdapter } from '../../../../src/main/bots/channels/adapter'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { accountId } from '../../../../src/main/bots/channels/registry'
import { pictureAction } from '../../../../src/main/bots/channels/onebot11/library'
import { messageParts, segments } from '../../../../src/main/bots/channels/onebot11/messages'

it('keeps originals only on save, scopes lookups and sends native stickers and images as one message', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-images-'))
  let journal = new ChannelJournal(root)
  const account: Account = { provider: 'onebot11', botId: 'b', appId: '123', secret: '' }
  const source: IncomingText = { id: '111', text: '[图片][GIF]', sender: '10', conversation: '5', kind: 'group' }
  const message = { ...source, id: '222', sender: '11' }
  const face = { emoji_id: 'ab'.repeat(16), emoji_package_id: '12', key: 'sticker-key', summary: '猫' }
  const media = messageParts([{ type: 'image', data: { file: 'opaque.png' } }, { type: 'mface', data: face }], account).media
  const scope = { account: accountId(account), message, blocked: [] }
  const image = vi.fn(async () => ({ bytes: Buffer.from('GIF89a'), mime: 'image/gif' }))
  const adapter: TextAdapter = { async run() {}, async reply() {}, image }
  const send = vi.fn(async (_input: Outgoing, _count: number) => ({ messageId: '999' }))
  const act = (request: ChannelPictureRequest) => pictureAction(request, account, message, journal, adapter,
    new AbortController().signal, () => true, send)
  try {
    const seq = journal.receive(scope.account, source, true)!
    journal.indexPictures(seq, source.id, media)
    const [sticker, picture] = journal.pictures(scope)
    const id = picture!.id
    expect(JSON.stringify(await act({ operation: 'list' }))).not.toContain(face.key)
    expect(await act({ operation: 'view', id })).toMatchObject({ type: 'image', mimeType: 'image/gif' })
    expect(journal.pictures(scope, id)[0]?.bytes).toBeUndefined()
    const favorite = vi.fn(async () => ({ savedTo: 'account', emojiId: 'native' }))
    adapter.favorite = favorite
    expect(await act({ operation: 'stickerSave', id })).toEqual({ savedTo: 'account', emojiId: 'native' })
    expect(favorite).toHaveBeenCalledWith({ operation: 'stickerSave', bytes: Buffer.from('GIF89a') }, expect.any(AbortSignal))
    const output = join(root, 'download.gif')
    await act({ operation: 'download', id, output })
    expect(await readFile(output, 'utf8')).toBe('GIF89a')
    expect(journal.pictures(scope, id)[0]?.saved).toBe(false)
    await act({ operation: 'save', id })
    expect(favorite).toHaveBeenCalledTimes(1)
    journal.close()
    journal = new ChannelJournal(root)
    image.mockClear()
    expect(await act({ operation: 'list', favorites: true })).toMatchObject([{ id, favorite: true }])
    expect(journal.pictures({ ...scope, account: 'other' }, id)).toEqual([])
    expect(journal.pictures({ ...scope, message: { ...message, conversation: '6' } }, id)).toEqual([])
    account.blocked = [{ kind: 'user', id: '10' }]
    await expect(act({ operation: 'view', id })).rejects.toThrow()
    account.blocked = []
    await act({ operation: 'send', ids: [sticker!.id, id], text: '两张' })
    expect(send).toHaveBeenCalledTimes(1)
    expect(await segments(send.mock.calls[0]![0])).toEqual([
      { type: 'text', data: { text: '两张' } }, { type: 'mface', data: face },
      { type: 'image', data: { file: 'base64://R0lGODlh' } }
    ])
    expect(image).not.toHaveBeenCalled()
    await act({ operation: 'forget', id })
    expect(journal.pictures(scope, id)[0]?.bytes).toBeUndefined()
    await act({ operation: 'save', id })
    journal.clear(scope.account)
    expect(journal.pictures(scope)).toEqual([])
  } finally {
    journal.close()
    await rm(root, { recursive: true, force: true })
  }
})
