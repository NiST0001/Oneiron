import { mindOf, type Bot, type BotChannel, type BotTurnEntry, type PeopleUpdate } from '../../../shared/bots'
import { conversation } from '../perception/experience'
import { replyError } from '../feedback/outcome'
import { channelReplyLines, groupReplyLines, replyLines } from '../channels/replies'
import { dialogueTime } from '../perception/time'
import { recentLinkPeers } from '../thinking/people'
import type { GroupRunner, GroupTurn } from '../groups'
import { afterContinue, CONTINUE, groupContext, replyBody } from './context'
export type { GroupCommand, GroupReporter } from './activity'

type Context = Awaited<ReturnType<typeof groupContext>>
interface MemberRuntime {
  call: BotChannel
  history(context: Context): Promise<Context['recent']>
  prepare(context: Context & { query: string }): Promise<{ endTurn?: boolean; waitSeconds?: number; details: object; contacts?: PeopleUpdate; prompt?: string }>
  respond(label: string, prompt: string, payload: object, project: (raw: string, usedTools: boolean, toolCompleted?: boolean) => string, images?: Context['images']): Promise<string>
  remember(entries: BotTurnEntry[], multiple: boolean): Promise<void>
}

export function readingDelay(seconds?: number) {
  return seconds && seconds > 0 && Number.isSafeInteger(seconds) && Number.isSafeInteger(Date.now() + seconds * 1000)
    ? seconds : undefined
}

// Only the public answer leaves the member runtime. Memory and relationship
// updates use the same group evidence, independently of the private SDK branch.
export async function runGroupTurn(turn: GroupTurn, bot: Bot, signal: AbortSignal, runtime: MemberRuntime, preparedContext?: Context): ReturnType<GroupRunner> {
  const serial = bot.settings.mode === 'cognition'
  const context = preparedContext ?? await groupContext(turn, serial, signal)
  signal.throwIfAborted()
  const { user, currentIndex, room, system, sourceId } = context
  const batch = new Set(turn.channelBatch ?? [user.seq])
  const prior = await runtime.history(context)
  signal.throwIfAborted()
  const recent = turn.reading
    ? [...prior, ...context.recent.filter(line => line.inBatch), ...context.updates]
    : [...prior, ...context.recent.slice(currentIndex)]
  if (turn.reading) recent.sort((a, b) => a.time - b.time || (a.seq ?? 0) - (b.seq ?? 0))
  const speakers = turn.reading ? recent.filter(line => line.inBatch && line.id.startsWith('channel:'))
    : turn.externalChannel ? context.recent.filter((_, i) => turn.messages[i]!.personId && batch.has(turn.messages[i]!.seq)) : []
  const transcript = speakers.map(m => `${m.name} [${m.id}]：${m.text}`)
  const recentDialogue = turn.reading ? recent : recent.with(prior.length,
    { ...recent[prior.length]!, text: '（本轮原文见顶层 user 字段）' })
  const prepared = await runtime.prepare({ ...context, recent: recentDialogue,
    query: turn.reading && transcript.length ? transcript.join('\n') : user.text })
  signal.throwIfAborted()
  const { details, prompt, waitSeconds } = prepared
  if (waitSeconds) return { text: '', waitSeconds }
  const directReading = turn.reading && bot.settings.mode === 'direct'
  const label = [room.name, !serial && turn.messages[currentIndex]!.text].filter(Boolean).join(' · ')
  // The action system prompt already carries the phase and this member's duty.
  const roster = room.roster.map(m => m.id === 'self' ? { ...m, duty: undefined } : m)
  let continueDiscussion = false
  let delay: number | undefined
  let silence: Awaited<ReturnType<GroupRunner>>['silence']
  const replySeq = serial && 'replySeq' in details && (typeof details.replySeq === 'number' || details.replySeq === null)
    ? details.replySeq : undefined
  const readingPrompt = directReading && 'recentDialogue 中每条发言分别标注 name、id、time。inBatch 表示本轮消息，mention 表示点名，seq 是消息序号，replyTarget 仅表示投递触发消息，media 为从 1 开始的附件编号。' +
    '最低阅读时间已到。若还需等对方补充，在调用工具前只输出 [[WAIT:秒数]]，例如 [[WAIT:5]]。到时重读，room.reading.waitedSeconds 是已额外等待的秒数。'
  if (prepared.endTurn && turn.externalChannel) silence = 'pass'
  const text = prepared.endTurn ? '' : await runtime.respond(label, [prompt, system, readingPrompt].filter(Boolean).join('\n'),
    serial ? details : { room: { name: room.name, announcement: room.announcement, roster, speaker: room.speaker,
      reading: room.reading, imageSources: context.images.length ? room.imageSources : undefined, nativeSources: room.nativeSources }, recentDialogue: dialogueTime(recentDialogue), user: turn.reading ? undefined : user.text, ...details },
    (raw, usedTools, toolCompleted) => {
      let answer = replyBody(raw.trimEnd())
      if (turn.reading) {
        const wait = directReading && !usedTools && /^\[\[WAIT:(\d+)\]\]$/.exec(answer.trimStart())
        if (wait) delay = readingDelay(Number(wait[1]))
        answer = replyBody(answer.replace(/\[\[WAIT\s*:[^\]]*\]\]/gi, '').trimEnd())
      }
      const head = answer.trimStart()
      const lines = turn.externalChannel ? (turn.reading ? groupReplyLines : channelReplyLines) : replyLines
      if ((serial || turn.externalChannel) && !lines(head).length) {
        silence = serial && toolCompleted ? 'tools' : !serial && head === '[[PASS]]' ? 'pass' : raw.trim() ? 'control' : 'empty'
        return ''
      }
      if (turn.phase === 'discuss' && head === '[[PASS]]') return ''
      if (turn.phase !== 'discuss') return answer
      continueDiscussion = head.startsWith(CONTINUE)
      return continueDiscussion ? afterContinue(head) : answer
    }, serial ? undefined : context.images)
  signal.throwIfAborted()
  if (delay) return { text: '', waitSeconds: delay }
  if (!text && !turn.externalChannel && !prepared.endTurn && silence !== 'tools') {
    const error = replyError(text, serial, false)
    return error ? { text, error } : { text }
  }

  const warnings: string[] = []
  const peers = turn.externalChannel ? [...new Set(speakers.map(m => m.id))]
    : room.roster.filter(m => m.id !== 'self').map(m => m.id)
  const mind = mindOf(bot.settings)
  const linkPeers = mind.network ? recentLinkPeers(recent).filter(id => !peers.includes(id)) : []
  const evidence = { peers, ...(linkPeers.length && { linkPeers }) }
  const { contacts } = prepared
  if (contacts && mind.people) {
    await runtime.call({ action: 'people', update: contacts, source: { turn: sourceId + ':' + turn.id, ...evidence } })
      .catch(error => warnings.push(String(error)))
  }
  if (!signal.aborted) {
    const input = turn.externalChannel ? [`【渠道：${room.name}】`,
      ...transcript,
      (!user.personId || !batch.has(user.seq)) && user.text].filter(Boolean)
      : context.recent.slice(currentIndex).map((m, i) => {
        const id = mind.people && m.id.startsWith('bot:') ? ` [${m.id}]` : ''
        return i ? `${m.name}${id}：${m.text}` : `【群聊：${room.name}】${id}${user.text}`
      })
    const lines = turn.externalChannel ? undefined : replyLines(text)
    const entries = conversation({ id: sourceId, parentId: null, time: user.time, role: 'user',
      text: input.join('\n'), ...evidence }, turn.id, lines?.map(line => line.text).join('\n') ?? text)
    await runtime.remember(entries, (lines?.length ?? 0) > 1).catch(error => warnings.push(String(error)))
  }
  return { text, continueDiscussion, ...(silence && { silence }), ...(replySeq !== undefined && { replySeq }), warning: warnings.join('\n') }
}
