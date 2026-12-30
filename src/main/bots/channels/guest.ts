import { createHash } from 'node:crypto'
import { lstat, mkdir } from 'node:fs/promises'
import { basename, dirname, join, resolve } from 'node:path'
import { ONEIRON_TOOLS as tools, CHANNEL_TOOLS } from '../../../shared/capabilities'
import type { GroupTurn } from '../../../shared/desktop-protocol/bot-groups'
import { guestOperations } from './onebot11/manage'

export function guestDirectory(runtime: string, turn: GroupTurn) {
  // channelTopic includes protocol, login, kind and conversation; runtime belongs to one bot.
  return resolve(runtime, 'qq-transfer', createHash('sha256').update(turn.group.id).digest('hex'))
}

// Rewrite before the permission hook so the approval shows the actual transfer path.
export async function guestInput(turn: GroupTurn, directory: string, name: string, args: Record<string, unknown>) {
  if (name === tools.relationship) {
    if (args.operation !== 'update' || (Array.isArray(args.links) && args.links.length)) throw new Error('普通渠道仅可更新已有的人物档案')
    return
  }
  if (!CHANNEL_TOOLS.has(name)) throw new Error('普通渠道来信仅开放聊天、资料和空间工具')
  const op = String(args.operation ?? 'send')
  if (args.target) {
    const target = args.target as { appId: string }
    if (turn.channelProvider !== 'onebot11' || target.appId !== turn.channelAppId ||
      (op !== 'send' && op !== 'stickerSend') || args.id != null || args.ids != null || args.messageId != null) {
      throw new Error('跨聊天只可用当前账号发送文字、文件或 账号收藏表情')
    }
  }
  if (name === tools.channelManage && !Object.hasOwn(guestOperations, op) && op !== 'help' && op !== 'accounts') {
    throw new Error('此操作仅供主人和内部会话使用')
  }
  if (name === tools.channelRead && op === 'unread') throw new Error('请用 recent 查看消息，保留阅读位置')
  if (!turn.channelAppId || !turn.channelProvider || (args.appId && args.appId !== turn.channelAppId) ||
    (args.provider && args.provider !== turn.channelProvider)) throw new Error('请使用当前渠道账号')
  if (name === tools.channelRead || name === tools.outreach) args.provider = turn.channelProvider
  if (name === tools.channelRead || name === tools.channelManage || (name === tools.outreach && op !== 'accounts')) args.appId = turn.channelAppId
  if (!args.file && !args.output && !(Array.isArray(args.files) && args.files.length)) return
  for (const dir of [dirname(directory), directory]) {
    await mkdir(dir, { recursive: true })
    if ((await lstat(dir)).isSymbolicLink()) throw new Error('请选择当前对话收发目录')
  }
  const local = async (value: unknown, input: boolean) => {
    if (typeof value !== 'string' || !value || /[\\/:\0]/.test(value) || value === '.' || value === '..' || basename(value) !== value) {
      throw new Error('收发文件只填当前聊天目录中的文件名')
    }
    const file = join(directory, value)
    if (input) {
      const stat = await lstat(file).catch(() => { throw new Error('当前聊天收发目录中找不到文件') })
      if (!stat.isFile() || stat.nlink !== 1) throw new Error('请选择收发目录中的普通文件')
    }
    return file
  }
  if (args.file) args.file = await local(args.file, true)
  if (args.output) args.output = await local(args.output, false)
  if (Array.isArray(args.files)) args.files = await Promise.all(args.files.map(file => local(file, true)))
}
