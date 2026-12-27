import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { deriveNativeAttachmentThumbnail } from '../../../../src/host/native/media/attachment-preview'
import { encodeNativePreviewPng } from '../../../../src/host/native/media/attachment-preview-codec'
import { splitReferenceBlocks } from '../../../../src/host/native/media/text-references'
import type { GroupTurn, Message } from '../../../../src/main/bots/groups'
import { captureAttachments, removeAttachments } from '../../../../src/main/bots/groups/attachments'
import { groupContext, prepareMessages, recentMessages } from '../../../../src/main/bots/groups/context'
import { botSettings } from '../../../../src/shared/bots'

let root: string
beforeEach(async () => { root = await mkdtemp(join(tmpdir(), 'oneiron-group-media-')) })
afterEach(() => rm(root, { recursive: true, force: true }))

const member = { botId: 'a', name: '编辑', duty: '审稿' }
const user: Message = { seq: 1, time: 10, name: '', text: '', botId: null, notice: 0 }
const turn: GroupTurn = { id: 't', phase: 'discuss', member, messages: [],
  group: { id: 'a', name: '剧组', mode: 'free', announcement: '', host: 'a', members: [member] } }

it('shares an attachment-only message as original image bytes, a text reference and local tool paths', async () => {
  const project = join(root, 'project'), assets = join(project, 'assets')
  await mkdir(assets, { recursive: true })
  const image = join(assets, '镜头.PNG'), video = join(assets, '片段.mp4')
  const notes = join(project, '拍摄 计划.md'), copy = join(assets, '拍摄 计划.md')
  const png = await encodeNativePreviewPng({ width: 1, height: 1, rgba: Uint8Array.of(30, 60, 90, 255) })
  await writeFile(image, png)
  await writeFile(video, Uint8Array.of(0, 255))
  await writeFile(notes, '黄昏拍摄')
  await writeFile(copy, '次日补拍')
  const attachments = await captureAttachments(root, 'a', [project, image, video, notes, copy])
  const [other] = await captureAttachments(root, 'b', [notes])
  await writeFile(notes, '已改稿')
  await rm(image)
  expect(attachments.map(a => a.kind)).toEqual(['directory', 'image', 'file', 'text', 'text'])
  expect(attachments[0]!.path).toBe(project)
  expect(await readFile(attachments[2]!.path)).toEqual(Buffer.from([0, 255]))
  const message = { ...user, attachments }
  const context = await groupContext({ ...turn, messages: [message] })
  expect(context.images).toEqual([
    { type: 'image', mimeType: 'image/png', data: Buffer.from(png).toString('base64') },
    { type: 'image', mimeType: 'video/mp4', data: Buffer.from([0, 255]).toString('base64') }
  ])
  await expect(deriveNativeAttachmentThumbnail(context.images[0]!, () => {})).resolves.toMatchObject({ width: 1, height: 1 })
  for (const a of attachments) expect(context.user.text).toContain(a.path)
  expect(splitReferenceBlocks(context.user.text).references).toMatchObject([
    { name: '拍摄_计划.md', content: '黄昏拍摄' }, { name: '拍摄_计划.md', content: '次日补拍' }
  ])
  expect(context.recent[0]?.text).toBe(context.user.text)
  expect(message.text).toBe('')
  expect(JSON.stringify(message)).not.toContain('黄昏拍摄')
  await removeAttachments(root, 'a')
  await expect(readFile(attachments[1]!.path)).rejects.toMatchObject({ code: 'ENOENT' })
  expect(await readFile(other!.path, 'utf8')).toBe('黄昏拍摄')
  expect(await readFile(notes, 'utf8')).toBe('已改稿')
})

it('rolls back only the failing batch before reporting the copy error', async () => {
  const notes = join(root, 'notes.md'), folder = join(root, 'group-attachments', 'a')
  await writeFile(notes, '稿件')
  await captureAttachments(root, 'a', [notes])
  const before = await readdir(folder)
  await expect(captureAttachments(root, 'a', [notes, join(root, 'missing')])).rejects.toMatchObject({ code: 'ENOENT' })
  expect(await readdir(folder)).toEqual(before)
})

it('uses prepared references for the token window and loads images only in the member runtime', async () => {
  const notes = join(root, 'notes.md'), image = join(root, 'image.png')
  await writeFile(notes, 'x'.repeat(12_000))
  const attachments = await captureAttachments(root, 'a', [notes])
  attachments.push({ kind: 'image', name: 'image.png', path: image, mimeType: 'image/png' })
  const current = { ...user, seq: 2, text: '核对', attachments }
  const settings = { ...botSettings('direct'), contextTokens: 2000 }
  const prepared = await prepareMessages([user, current])
  await rm(notes)
  await removeAttachments(root, 'a')
  expect(await prepareMessages(prepared)).toBe(prepared)
  expect(recentMessages(prepared, settings)).toEqual([prepared[1]])
  expect(JSON.stringify(current)).not.toContain('reference-content')
  await writeFile(image, 'photo')
  const context = await groupContext({ ...turn, messages: JSON.parse(JSON.stringify(prepared)) })
  expect(context.user.text).toContain('x'.repeat(12_000))
  expect(context.images[0]?.data).toBe(Buffer.from('photo').toString('base64'))
})

it('keeps quoted evidence and prior paths without reloading historical files, and guides later rounds', async () => {
  const path = join(root, '图.jpg'), notes = join(root, 'old.txt')
  await writeFile(path, 'old')
  await writeFile(notes, 'old text')
  const previous = { ...user, attachments: await captureAttachments(root, 'a', [path, notes]) }
  await removeAttachments(root, 'a')
  await writeFile(path, 'new')
  const current = { ...user, seq: 3, text: '看新版', quote: { seq: 2, name: '导演', text: '换个角度' },
    attachments: await captureAttachments(root, 'a', [path]) }
  const reply = { ...user, seq: 4, botId: 'a', name: '编辑', text: '好' }
  const messages = await prepareMessages([previous, current, reply])
  expect(recentMessages(messages, { ...botSettings('direct'), contextTokens: 10 })).toEqual([current, reply])
  const context = await groupContext({ ...turn, messages, round: 2 })
  expect(context.images.map(i => i.data)).toEqual([Buffer.from('new').toString('base64')])
  for (const a of previous.attachments) expect(context.recent[0]?.text).toContain(a.path)
  expect(context.recent[0]?.text).not.toContain('old text')
  expect(context.user.text).toContain('引用 #2 导演：换个角度')
  expect(context.recent[1]?.text).toBe(context.user.text)
  expect(context.system).toContain('第 2 轮互评')
  expect(context.room.instruction).toContain('[[PASS]]')
  expect((await groupContext({ ...turn, messages })).system).not.toContain('互评')
})
