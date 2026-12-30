import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import type { ChannelChatRequest } from '../../../../src/shared/bots'
import type { Account, IncomingText } from '../../../../src/main/bots/channels/adapter'
import { attachmentBytes, chatAction } from '../../../../src/main/bots/channels/onebot11/chat'
import { parseMessage } from '../../../../src/main/bots/channels/onebot11/messages'

function fixture(group = true) {
  const account: Account = { botId: 'bot', provider: 'onebot11', appId: '123', secret: '', blocked: [{ kind: 'user', id: '5' }] }
  const current: IncomingText = { id: '7', sender: '42', kind: group ? 'group' : 'direct', conversation: group ? '9' : '42', text: 'hi' }
  const row = { message_id: 7, message_type: group ? 'group' : 'private', group_id: 9, user_id: 42,
    message: [{ type: 'file', data: { file_id: 'h', name: 'a.txt' } }] }
  const call = vi.fn(async (action: string, params: any) => {
    if (action === 'get_msg') return { ...row, message_id: params.message_id, ...(params.message_id === 8 && { user_id: 123, target_id: 42 }),
      ...(params.message_id === 10 && { group_id: 88, user_id: 88 }) }
    if (action.endsWith('_history')) return { messages: [row, { ...row, user_id: 5 }, { ...row, group_id: 88, user_id: 88 }] }
    if (action.startsWith('send_') || action.startsWith('forward_')) return { message_id: 33 }
    if (action === 'get_file' || action === 'get_record') return { base64: 'YWJj' }
    if (action === 'get_group_list') return [{ group_id: 9, group_name: 'group' }]
    if (action.endsWith('_list')) return [{ user_id: 42, nickname: 'A' }, { user_id: 5 }]
    if (action.endsWith('_info')) return { user_id: 42, nickname: 'A' }
    if (action === 'get_emoji_likes') return { emoji_like_list: [{ user_id: '42', nick_name: 'A' }, { user_id: '5' }] }
    if (action === 'get_msg_emoji_likes') return [{ emoji_id: '66', count: 1 }]
    return null
  })
  const signal = new AbortController().signal
  const run = (request: ChannelChatRequest, active = () => true) => chatAction({ call } as any, account, current, request, signal, active)
  return { run, call, signal, account, current }
}

it.each([false, true])('routes quotes and single/merged forwards to the current chat (group=%s)', async group => {
  const { run, call, signal } = fixture(group)
  const target = group ? { group_id: 9 } : { user_id: 42 }
  const receipt = await run({ operation: 'send', text: 'hi', face: 1, messageId: '7' })
  expect(receipt.sent?.id).toBe('33')
  expect(call).toHaveBeenLastCalledWith(group ? 'send_group_msg' : 'send_private_msg', { ...target, message: [
    { type: 'reply', data: { id: '7' } }, { type: 'text', data: { text: 'hi' } }, { type: 'face', data: { id: '1' } }
  ] }, signal)
  await run({ operation: 'forward' })
  expect(call).toHaveBeenLastCalledWith(group ? 'forward_group_single_msg' : 'forward_friend_single_msg', { ...target, message_id: 7 }, signal)
  await run({ operation: 'forward', messageIds: ['8', '7'] })
  expect(call).toHaveBeenLastCalledWith(group ? 'send_group_forward_msg' : 'send_private_forward_msg', { ...target,
    messages: ['8', '7'].map(id => ({ type: 'node', data: { id } })) }, signal)
  await expect(run({ operation: 'forward', messageId: '10' })).rejects.toThrow('当前聊天')
  await expect(run({ operation: 'send', text: 'late' }, () => false)).rejects.toThrow('结束')
})

it('sends voice, video and file bytes and downloads a selected attachment', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-chat-'))
  const { run, call, signal, account } = fixture(false)
  try {
    const file = join(root, 'a.txt'), output = join(root, 'copy.txt')
    await writeFile(file, 'abc')
    for (const media of ['record', 'video', 'file'] as const) {
      await run({ operation: 'send', file, media })
      expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ user_id: 42, message: [{ type: media, data: { file: 'base64://YWJj' } }] })
    }
    await run({ operation: 'download', output })
    expect(await readFile(output, 'utf8')).toBe('abc')
    expect(call).toHaveBeenLastCalledWith('get_file', { file_id: 'h' }, signal)
    const message = parseMessage({ post_type: 'message', message_type: 'private', user_id: 42, message_id: 7,
      message: '[CQ:record,file=voice][CQ:video,file=video]' }, account)
    expect(message?.media?.map(item => item.fileId)).toEqual(['voice', 'video'])
    await attachmentBytes({ call } as any, 'voice', signal, undefined, true)
    expect(call).toHaveBeenLastCalledWith('get_record', { file: 'voice', out_format: 'wav' }, signal)
  } finally { await rm(root, { recursive: true, force: true }) }
})

it('downloads URL-only files without requesting a missing handle', async () => {
  const fetch = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('attached'))
  const call = vi.fn()
  try {
    const bytes = await attachmentBytes({ call }, '', new AbortController().signal, 'https://example.invalid/file')
    expect(bytes.toString()).toBe('attached')
    expect(call).not.toHaveBeenCalled()
  } finally { fetch.mockRestore() }
})

it('discards a history response if access ended while waiting', async () => {
  const { run, call } = fixture()
  let active = true
  call.mockImplementationOnce(async () => { active = false; return { messages: [] } })
  await expect(run({ operation: 'history' }, () => active)).rejects.toThrow('已结束')
})

it('distinguishes sender, trigger and quoted message for reactions', async () => {
  const { run, call, current, signal } = fixture()
  await expect(run({ operation: 'react', emojiId: '66', messageId: '42' })).rejects.toThrow('账号 ID')
  await expect(run({ operation: 'reactions', messageId: 'quoted' })).rejects.toThrow('没有引用')
  expect(call).not.toHaveBeenCalled()
  current.quoteId = '8'
  expect((await run({ operation: 'reactions', emojiId: '66', messageId: 'quoted' })).result)
    .toEqual([{ emojiId: '66', count: 1, users: [{ user_id: '42', nickname: 'A' }] }])
  expect(call).toHaveBeenLastCalledWith('get_emoji_likes', { message_id: 8, emoji_id: '66' }, signal)
  await run({ operation: 'react', emojiId: '66', messageId: 'quoted' })
  expect(call).toHaveBeenLastCalledWith('set_msg_emoji_like', { message_id: 8, emoji_id: '66', set: true }, signal)
})

it('limits recalls to self, marks read and handles group reactions and pokes', async () => {
  const { run, call, signal } = fixture()
  await expect(run({ operation: 'recall', messageId: '7' })).rejects.toThrow('本账号')
  await run({ operation: 'recall', messageId: '8' })
  expect(call).toHaveBeenLastCalledWith('delete_msg', { message_id: 8 }, signal)
  await run({ operation: 'poke' })
  expect(call).toHaveBeenLastCalledWith('group_poke', { group_id: 9, user_id: 42 }, signal)
  await run({ operation: 'read' })
  expect(call).toHaveBeenLastCalledWith('mark_msg_as_read', { group_id: 9 }, signal)
  for (const remove of [true, false]) {
    await run({ operation: 'react', remove, emojiId: '66' })
    expect(call).toHaveBeenLastCalledWith('set_msg_emoji_like', { message_id: 7, emoji_id: '66', set: !remove }, signal)
  }
  expect((await run({ operation: 'reactions' })).result).toEqual([{ emojiId: '66', count: 1 }])
  const direct = fixture(false)
  await direct.run({ operation: 'poke' })
  expect(direct.call).toHaveBeenLastCalledWith('friend_poke', { user_id: 42 }, direct.signal)
  await direct.run({ operation: 'read', messageId: '7' })
  expect(direct.call).toHaveBeenLastCalledWith('mark_msg_as_read', { message_id: 7 }, direct.signal)
  await expect(fixture(false).run({ operation: 'reactions' })).rejects.toThrow('群聊')
})

it('reopens nested forwarded text and individual pictures from the quoted chat message', async () => {
  const { run, call, current } = fixture()
  current.quoteId = '8'
  const request = { operation: 'message', messageId: 'quoted' } as const
  const prepare = () => call.mockResolvedValueOnce({ message_type: 'group', message_id: 8, group_id: 9,
    user_id: 42, message: '[CQ:forward,id=a]' } as any)
    .mockResolvedValueOnce({ messages: [{ user_id: 5, message: 'hidden' }, { user_id: 42, message: 'outer[CQ:forward,id=b]' }] } as any)
  prepare().mockRejectedValueOnce(new Error('private error'))
  expect(JSON.stringify(await run(request))).toContain('合并转发读取失败')
  const nested = { messages: [{ user_id: 42, message: 'inner[CQ:image,file=a.gif]' }] } as any
  prepare().mockResolvedValueOnce(nested)
  const result = await run(request)
  expect(result.result).toMatchObject({ pictures: 1, forwarded: [expect.stringContaining('outer'), expect.stringContaining('inner')] })
  prepare().mockResolvedValueOnce(nested).mockResolvedValueOnce({ base64: 'R0lGOA==' })
  expect((await run({ ...request, attachment: 1 })).result).toMatchObject({ type: 'image', mimeType: 'image/gif' })
  await expect(run({ ...request, messageId: '10' })).rejects.toThrow('当前聊天')
})

it('projects only matching chat history and available contacts', async () => {
  const { run } = fixture()
  await expect(run({ operation: 'history', messageId: '10' })).rejects.toThrow('当前聊天')
  expect((await run({ operation: 'history' })).result).toMatchObject([{ messageId: '7', sender: '42', attachments: [{ name: 'a.txt' }] }])
  expect((await run({ operation: 'message' })).result).toMatchObject({ text: '[文件 a.txt]' })
  const direct = fixture(false)
  await direct.run({ operation: 'history', messageId: '7', count: 12 })
  expect(direct.call).toHaveBeenLastCalledWith('get_friend_msg_history', { user_id: 42, count: 12, message_id: 7 }, direct.signal)
  expect((await run({ operation: 'groups' })).result).toEqual([{ groupId: '9', name: 'group' }])
  for (const operation of ['friends', 'members', 'member', 'profile'] as const) {
    expect((await run({ operation })).result).toMatchObject([{ userId: '42', nickname: 'A' }])
  }
})
