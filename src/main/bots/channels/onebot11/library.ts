import { readFile } from 'node:fs/promises'
import { downloadFile } from './download'
import type { ChannelPictureRequest } from '../../../../shared/bots'
import { nativeAttachmentMimeType } from '../../../../shared/desktop-protocol/native-attachments'
import type { Account, ChannelMedia, IncomingText, Outgoing, ReplyPicture, TextAdapter } from '../adapter'
import type { ChannelJournal } from '../journal'
import { accountId } from '../registry'
import { groupSettings } from '../settings'
import { messageParts } from './messages'

type Picture = ReturnType<ChannelJournal['pictures']>[number]

export async function pictureAction(request: ChannelPictureRequest, account: Account, message: IncomingText,
  journal: ChannelJournal, adapter: TextAdapter, signal: AbortSignal, allowed: () => boolean,
  send: (input: Outgoing, count: number) => Promise<{ messageId: string }>) {
  const scope = () => ({ account: accountId(account), message,
    blocked: account.blocked?.filter(p => p.kind === 'user').map(p => p.id) ?? [] })
  const check = () => {
    if (!allowed()) throw new Error('渠道消息已结束')
    if (message.kind === 'group' && !groupSettings(account, message.conversation).images) throw new Error('此群已关闭图片接收')
  }
  function find(id?: number) {
    check()
    const row = id && journal.pictures(scope(), id)[0]
    if (!row) throw new Error('请从当前对话的图片列表选择编号')
    return row
  }
  async function load(row: Picture) {
    if (row.bytes) return { bytes: row.bytes, mime: row.mime }
    const current = row.source === message.id ? message.media?.filter(item => item.mime.startsWith('image/'))[row.position] : undefined
    const cached: ChannelMedia | undefined = row.face ? messageParts([{ type: 'mface', data: row.face }], account).media[0]
      : row.fileId ? { fileId: row.fileId, name: row.fileId, mime: row.mime, url: '' } : undefined
    const item = current ?? cached
    if (item) {
      try { return await adapter.image!(item, signal) } catch { signal.throwIfAborted() }
    }
    const fresh = (await adapter.messageImages!(message, row.origin, signal))[row.ordinal]
    if (!fresh || fresh.author !== row.author) throw new Error('原图已失效，请重新发图')
    return adapter.image!(fresh, signal)
  }
  const { operation = 'send', id, text } = request
  if (operation === 'list') {
    check()
    return journal.pictures(scope(), undefined, request.favorites, request.before).map(row => ({
      id: row.id, sender: row.author, messageId: row.source, time: row.time, position: row.position + 1, mime: row.mime,
      favorite: row.saved, sticker: row.face?.summary, current: row.source === message.id
    }))
  }
  const emojiId = request.emojiId?.trim()
  if (operation === 'stickerList' || operation === 'stickerDetails') {
    return adapter.favorite!({ operation, count: request.count }, signal)
  }
  if (operation === 'stickerDelete' || operation === 'stickerPin' || operation === 'stickerRename' || operation === 'stickerSend') {
    if (!emojiId) throw new Error('请用 stickerList 查询 账号表情编号 emojiId')
    if (operation === 'stickerSend') return send({ emojiId }, 1)
    if (operation === 'stickerRename' && request.description === undefined) throw new Error('请填写表情描述 description')
    return adapter.favorite!({ operation, emojiId, description: request.description }, signal)
  }
  if (operation === 'stickerSave') {
    if (!!request.file === (id != null)) throw new Error('请指定一张聊天图片 id 或本机图片 file')
    if (request.file && !nativeAttachmentMimeType(request.file)) throw new Error('请选择本机图片')
    const bytes = request.file ? await readFile(request.file, { signal }) : (await load(find(id))).bytes
    if (id != null) find(id)
    if (!allowed()) throw new Error('渠道消息已结束')
    return adapter.favorite!({ operation, bytes }, signal)
  }
  if (operation === 'stickerView' || operation === 'download') {
    if (operation === 'stickerView' && !emojiId) throw new Error('请指定 账号表情编号 emojiId')
    if (emojiId && id != null) throw new Error('请只选择一个图片来源')
    const { bytes, mime } = emojiId ? await adapter.favoriteImage!(emojiId, signal) : await load(find(id))
    if (id != null) find(id)
    if (!allowed()) throw new Error('渠道消息已结束')
    if (operation === 'stickerView') return { type: 'image' as const, data: bytes.toString('base64'), mimeType: mime }
    if (!request.output) throw new Error('请指定下载文件路径 output')
    await downloadFile(request.output, bytes, signal)
    return { path: request.output, mime, bytes: bytes.length }
  }
  if (operation !== 'send') {
    const row = find(id)
    if (operation === 'forget') return { removed: journal.favoritePicture(row.id, null, row.mime) }
    const { bytes, mime } = await load(row)
    find(row.id)
    if (operation === 'save') return { saved: journal.favoritePicture(row.id, bytes, mime) }
    return { type: 'image' as const, data: bytes.toString('base64'), mimeType: mime }
  }
  const files = [...(request.file ? [request.file] : []), ...request.files ?? []]
  if (files.some(file => !nativeAttachmentMimeType(file))) throw new Error('请选择本机图片')
  const pictures: ReplyPicture[] = files.map(file => ({ file }))
  const refs = [...(id ? [id] : []), ...request.ids ?? []]
  for (const ref of refs) {
    const row = find(ref)
    pictures.push(row.face && !request.asImage ? { face: row.face } : { bytes: (await load(row)).bytes })
  }
  if (!pictures.length) throw new Error('请选择要回复的图片')
  for (const ref of refs) find(ref)
  return send(files.length === 1 && !refs.length ? { file: files[0], text, kind: 'image' } : { text, pictures }, pictures.length)
}
