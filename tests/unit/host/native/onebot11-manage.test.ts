import { mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { expect, it, vi } from 'vitest'
import { guestDirectory, guestInput } from '../../../../src/main/bots/channels/guest'
import { ownerBatch, channelPersonId } from '../../../../src/main/bots/channels/identity'
import { ChannelJournal } from '../../../../src/main/bots/channels/journal'
import { parseMessage } from '../../../../src/main/bots/channels/onebot11/messages'
import { manage } from '../../../../src/main/bots/channels/onebot11/manage'

it('keeps request flags and recalls in the correct account, outside regular chat and retry queues', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-events-'))
  const journal = new ChannelJournal(root)
  const account = { botId: 'b', provider: 'onebot11', appId: '1', secret: '', blocked: [] }
  try {
    for (const data of [{ request_type: 'friend', comment: 'hi', flag: 'flag' }, { request_type: 'group', group_id: 9, flag: 'join' },
      { notice_type: 'group_increase', group_id: 9 }, { notice_type: 'group_decrease', group_id: 9 },
      { notice_type: 'friend_recall', message_id: 7 }, { notice_type: 'group_recall', group_id: 9, message_id: 8 }]) {
      const frame = { post_type: 'request_type' in data ? 'request' : 'notice', user_id: 3, time: 123, ...data }
      expect(parseMessage({ ...frame, self_id: 2 }, account)).toBeUndefined()
      const event = parseMessage(frame, account)!
      expect(journal.recordNotice('a', event)).toBe(1)
      expect(journal.recordNotice('a', event)).toBe(0)
    }
    expect(journal.activity('a')).toHaveLength(6)
    expect(journal.notifications('a')[0]).toMatchObject({ room: '9', messageId: 8 })
    expect(journal.notifications('a', 1, 2)[0]).toMatchObject({ flag: 'flag' })
    expect(journal.notifications('b')).toEqual([])
    for (const sub_type of ['add', 'remove']) {
      const event = parseMessage({ post_type: 'notice', notice_type: 'group_msg_emoji_like', sub_type, time: 123,
        user_id: 3, group_id: 9, message_id: 7, message_seq: 55, likes: [{ emoji_id: '66', count: 1 }] }, account)!
      journal.recordNotice('a', event)
    }
    const reactions = journal.recentReactions('a', '9', 0, 10, [])
    expect(reactions.map(r => r.action)).toEqual(['add', 'remove'])
    expect(reactions[0]).toMatchObject({ messageId: '7', userId: '3', likes: [{ emojiId: '66', count: 1 }] })
    expect(journal.recentReactions('a', '9', 0, 10, ['3'])).toEqual([])
    expect(journal.recentReactions('a', '8', 0, 10, [])).toEqual([])
    expect(journal.pending('a')).toEqual([])
    journal.clear('a')
    expect(journal.notifications('a')).toEqual([])
  } finally { journal.close(); await rm(root, { recursive: true, force: true }) }
})

it('uses actual senders for the entire owner batch, including room-scoped official IDs', () => {
  const account = { botId: 'b', provider: 'onebot11', appId: '1', secret: '' }
  const message = { id: '5', kind: 'group' as const, conversation: '9', sender: '42', text: '42', nickname: '42' }
  const other = { message: { ...message, sender: '23', quoteId: '42' } }
  expect(ownerBatch('11，42', account, [{ message }])).toBe(true)
  expect(ownerBatch('42', account, [other, { message }])).toBe(false)
  expect(ownerBatch('42', account, [other])).toBe(false)
  account.provider = 'qq'
  expect(ownerBatch('42', account, [{ message }])).toBe(false)
  const id = channelPersonId(account, message)
  expect(ownerBatch(id, account, [{ message }])).toBe(true)
  expect(ownerBatch(id, account, [{ message: { ...message, conversation: '2' } }])).toBe(false)
})

it('scopes QQ guest files and operations to the real account and conversation', async () => {
  const root = await mkdtemp(join(tmpdir(), 'oneiron-guest-'))
  try {
    const turn = { channelProvider: 'onebot11', channelAppId: '1', group: { id: 'chat-a' } } as any
    const dir = guestDirectory(root, turn)
    const run = (args: Record<string, unknown>, tool = 'oneiron_channel_manage') => guestInput(turn, dir, tool, args)
    await run({ operation: 'update', people: [{ id: 'self', name: '阿星' }] }, 'oneiron_relationship')
    for (const args of [{ operation: 'lookup' }, { operation: 'history' }, { operation: 'update', links: [{}] }]) {
      await expect(run(args, 'oneiron_relationship')).rejects.toThrow('仅可更新已有的人物档案')
    }
    const download = { output: 'a.png' }
    await run(download, 'oneiron_reply_image')
    expect(download.output).toBe(join(dir, 'a.png'))
    await writeFile(download.output, 'data')
    await run({ operation: 'send_qzone_msg', files: ['a.png'] })
    await run({ operation: 'set_qq_profile' })
    await run({ operation: 'get_friend_msg_history' })
    for (const operation of ['set_group_ban', 'set_friend_add_request', 'delete_friend', 'set_group_leave', 'set_friend_remark']) {
      await expect(run({ operation })).rejects.toThrow()
    }
    for (const tool of ['bash', 'edit', 'read', 'codemode', 'oneiron_group', 'oneiron_sessions', 'mcp__foo']) {
      await expect(run({}, tool)).rejects.toThrow()
    }
    await expect(run({ operation: 'send', appId: '2' }, 'oneiron_outreach')).rejects.toThrow()
    await expect(run({ operation: 'send', file: '../a.png' }, 'oneiron_outreach')).rejects.toThrow()
    await symlink(download.output, join(dir, 'link'))
    await expect(run({ operation: 'set_qq_avatar', files: ['link'] })).rejects.toThrow()
    turn.group.id = 'chat-b'
    await expect(guestInput(turn, guestDirectory(root, turn), 'oneiron_channel_chat', { file: 'a.png' })).rejects.toThrow()
  } finally { await rm(root, { recursive: true, force: true }) }
})

function fixture() {
  const call = vi.fn(async (action: string, _params: object, _signal: AbortSignal): Promise<unknown> => {
    if (action === 'get_msg') return { group_id: 9, message_id: 88 }
    if (action === 'get_group_file_url') return { url: 'data:text/plain,abc' }
    return null
  })
  const signal = new AbortController().signal
  const run = (operation: string, params: Record<string, unknown>, files?: string[], output?: string) =>
    manage({ call } as any, { botId: 'b', provider: 'onebot11', appId: '1', secret: '' }, { appId: '1', operation, params, files, output }, signal)
  return { run, call, signal }
}

it('rechecks the block list after the group lookup', async () => {
  const account = { botId: 'b', provider: 'onebot11', appId: '1', secret: '', blocked: [] as { kind: 'group'; id: string }[] }
  const call = vi.fn(async () => {
    account.blocked.push({ kind: 'group', id: '9' })
    return { group_id: 9, message_id: 88 }
  })
  await expect(manage({ call } as any, account, { appId: '1', operation: 'delete_msg',
    params: { group_id: 9, message_id: 88 } }, new AbortController().signal)).rejects.toThrow('黑名单')
  expect(call).toHaveBeenCalledTimes(1)
})

it('stops before fetching a group file when the group is blocked during URL lookup', async () => {
  const account = { botId: 'b', provider: 'onebot11', appId: '1', secret: '', blocked: [] as { kind: 'group'; id: string }[] }
  const call = async () => {
    account.blocked.push({ kind: 'group', id: '9' })
    return { url: 'data:text/plain,abc' }
  }
  const fetch = vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('unexpected download'))
  try {
    await expect(manage({ call } as any, account, { appId: '1', operation: 'download_group_file',
      params: { group_id: 9, file_id: 'a' }, output: 'unused' }, new AbortController().signal)).rejects.toThrow('黑名单')
    expect(fetch).not.toHaveBeenCalled()
  } finally { fetch.mockRestore() }
})

it('removes a broken download so the original filename can be retried', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'qq-file-'))
  const output = join(dir, 'file')
  const fetch = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(new Response(new ReadableStream({
    start(c) { c.enqueue(new Uint8Array([1])) }, pull(c) { c.error(new Error('lost')) }
  })))
  const { run } = fixture()
  const download = () => run('download_group_file', { group_id: 9, file_id: 'a' }, [], output)
  try {
    await expect(download()).rejects.toThrow('lost')
    await download()
    expect(await readFile(output, 'utf8')).toBe('abc')
  } finally { fetch.mockRestore(); await rm(dir, { recursive: true, force: true }) }
})

it('checks group ownership for moderation and preserves explicit negative choices', async () => {
  const { run, call, signal } = fixture()
  for (const op of ['delete_msg', 'set_essence_msg', 'delete_essence_msg']) {
    await expect(run(op, { group_id: 1, message_id: 88 })).rejects.toThrow('不匹配')
    await run(op, { group_id: 9, message_id: 88 })
    expect(call).toHaveBeenLastCalledWith(op, { message_id: 88 }, signal)
  }
  for (const [op, params] of Object.entries({
    set_group_ban: { group_id: 9, user_id: 2, duration: 0 }, set_group_admin: { group_id: 9, user_id: 2, enable: false },
    set_group_kick_members: { group_id: 9, user_id: [1, 2] }, set_group_add_request: { flag: 'f', approve: false },
    _send_group_notice: { group_id: 9, content: 'hello', pinned: 0 }, _del_group_notice: { group_id: 9, notice_id: 'n' }
  })) {
    await run(op, params)
    expect(call).toHaveBeenLastCalledWith(op, params, signal)
  }
})

it('preserves account choices and accepts only declared actions and media fields', async () => {
  const { run, call, signal } = fixture()
  for (const [op, params] of Object.entries({
    set_friend_add_request: { flag: 'abc', approve: false }, delete_friend: { user_id: 1, block: false },
    set_qq_profile: { nickname: 'A', sex: 0 }, set_friend_remark: { user_id: 2, remark: '' },
    set_qzone_msg_right: { tid: 'abc', ugc_right: 16, target_uins: [1] }, comment_qzone: { tid: 'abc', content: 'ok' }
  })) {
    await run(op, params)
    expect(call).toHaveBeenLastCalledWith(op, params, signal)
  }
  await expect(run('send_qzone_msg', { content: 'hi', images: ['/a'] })).rejects.toThrow('images')
  await expect(run('get_credentials', {})).rejects.toThrow()
  await expect(run('set_friend_add_request', { flag: 'abc' })).rejects.toThrow('approve')
  expect(call).toHaveBeenCalledTimes(6)
})

it('handles group file lifecycle and projects local uploads only through files', async () => {
  const { run, call, signal } = fixture()
  const dir = await mkdtemp(join(tmpdir(), 'oneiron-files-'))
  const file = join(dir, 'a.txt'), group = { group_id: 9 }, item = { ...group, file_id: 'id' }
  try {
    await writeFile(file, 'abc')
    await run('send_qzone_msg', { content: 'abc', ugc_right: 64 }, [file, file])
    expect(call).toHaveBeenLastCalledWith('send_qzone_msg', { content: 'abc', ugc_right: 64, images: ['base64://YWJj', 'base64://YWJj'] }, signal)
    await run('upload_group_file', { ...group, folder: '/2' }, [file])
    expect(call).toHaveBeenCalledWith('upload_group_file', { ...group, file: 'base64://YWJj', name: 'a.txt', folder: '/2' }, signal)
    await expect(run('upload_group_file', { ...group, file })).rejects.toThrow('file')
    const output = join(dir, 'out')
    await run('download_group_file', item, [], output)
    expect(await readFile(output, 'utf8')).toBe('abc')
    await expect(run('download_group_file', item, [], output)).rejects.toMatchObject({ code: 'EEXIST' })
    for (const [operation, params] of Object.entries({
      get_group_root_files: group, get_group_file_system_info: group, get_group_files_by_folder: { ...group, folder_id: '/2' },
      create_group_file_folder: { ...group, name: 'folder' }, rename_group_file_folder: { ...group, folder_id: '/2', new_folder_name: 'f' },
      rename_group_file: { ...item, new_name: 'b' }, move_group_file: { ...item, parent_directory: '/2', target_directory: '/' },
      trans_group_file: item, delete_group_file: item, delete_group_file_folder: { ...group, folder_id: '/2' }
    })) {
      await run(operation, params)
      expect(call).toHaveBeenLastCalledWith(operation, params, signal)
    }
  } finally { await rm(dir, { recursive: true, force: true }) }
})
