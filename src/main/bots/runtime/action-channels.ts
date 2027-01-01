import { basename } from 'node:path'
import type { Bot, BotChannel, WakePlan } from '../../../shared/bots'
import type { WakeTurn } from '../autonomy/wake'
import { guestOperations } from '../channels/onebot11/manage'
import type { botState } from '../evolution/reflection'
import { destination, sentReceipt } from '../feedback/audience'
import { memoryPolicy } from '../feedback/memory-policy'
import type { GroupTurn } from '../groups'
import type { BotTurn } from './turn'

interface Context {
  cognitive: boolean
  profile(): Promise<Bot>
  state: Pick<ReturnType<typeof botState>, 'paused' | 'recordSent'>
  currentTurn(): GroupTurn | undefined
  readonly bot: Bot
  readonly round: BotTurn
  readonly activeWake?: WakeTurn
}

export function actionChannels(call: BotChannel, context: Context) {
  const { cognitive, profile, state, currentTurn } = context
  const planActivity: BotChannel = async (op, signal) => {
    const result = await call(op, signal)
    if (context.activeWake && op.action === 'wakeup' && op.edit.operation !== 'list') {
      context.activeWake.link(result as { changedId?: string; plans: WakePlan[] },
        context.activeWake.immediate && op.edit.operation === 'schedule' && op.edit.continueGoal)
    }
    return result
  }
  const social: BotChannel = async (operation, signal) => {
    const turn = currentTurn()
    const guest = turn?.externalChannel && !turn.channelOwner
    if (guest && (operation.action === 'channelManage' || operation.action === 'outreach') &&
      operation.request.operation === 'accounts') return [{ provider: turn.channelProvider, appId: turn.channelAppId }]
    if (guest && operation.action === 'channelManage' &&
      !Object.hasOwn(guestOperations, operation.request.operation)) {
      throw new Error('此操作仅供主人和内部会话使用')
    }
    if (guest && operation.action === 'channelConnection') throw new Error('仅主人可操作消息渠道')
    const target = cognitive && memoryPolicy(context.bot).enabled ? destination(operation) : undefined
    if (context.activeWake && (operation.action === 'channelConnection' || operation.action === 'channelManage' || operation.action === 'replyImage' || operation.action === 'channelChat' ||
      ((operation.action === 'group' || operation.action === 'outreach') && operation.request.operation === 'send'))) {
      const { wakeup } = await profile()
      if (!wakeup?.enabled) throw new Error('自主活动已关闭')
      if (target?.person && await state.paused(target.person, context.activeWake.psyche?.contact))
        throw new Error('对方尚未回应或希望暂停，暂缓主动联系')
    }
    signal?.throwIfAborted()
    const result = await call(operation, signal)
    const receipt = sentReceipt(target, result)
    if (receipt && receipt.room !== turn?.group.id) {
      if (context.activeWake) context.activeWake.receipts.push({ ...receipt, written: target?.written })
      else await state.recordSent({ ...receipt, written: target?.written }, context.round.contact).catch(error => console.warn('记录主动联系失败', error))
    }
    if (guest && (operation.action === 'channelChat' || operation.action === 'replyImage') &&
      operation.request.operation === 'download' && operation.request.output) {
      return { ...result as object, path: basename(operation.request.output) }
    }
    return result
  }

  return { social, planActivity, currentTurn }
}
