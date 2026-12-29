import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel, WakeEdit } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'

export const wakeupGuidance = `任务需要等待、延后处理或持续跟进时，主动考虑用 ${ONEIRON_TOOLS.wakeup} 安排下次检查，无需等用户再次提醒。先用 list 核对已有计划。同一任务优先用 update 调整，缺少计划时用 schedule 指定等待秒数和唤醒意图，写清目标、当前进度和下一步。任务完成或取消后，用 cancel 清理该任务多余的计划。可根据自身目标、兴趣和近期经历，自主安排下一次唤醒。唤醒时仅为当前目标的下一步指定 continueGoal:true，其他目标单独安排。可以继续探索感兴趣的事，适时分享新发现、接续上次的话题，或问问对方惦记的事。联系前考虑彼此的熟悉程度、当前时间和上次联系的情况。无事可休息。`

export function wakeupTool(call: BotChannel, enabled: () => boolean) {
  return defineTool({
    name: ONEIRON_TOOLS.wakeup, label: '自主唤醒',
    prepareLoadout: () => enabled() ? {} : { hiddenDeclarations: [ONEIRON_TOOLS.wakeup] },
    description: 'Manage your own one-shot wakeups. list returns settings and pending plans with id and Unix milliseconds at. During a wake, set continueGoal:true only on the next step of this same goal. schedule requires seconds from now and a self-contained intent (goal, progress, next action). update by id changes seconds or intent; cancel by id. Proactively schedule follow-ups for delayed work or pending results, including from a wake. List first, update matching plans, and cancel obsolete plans for this task when finished. Plan future activities from your own goals and memories. Schedule the next wake yourself if needed; there is no recurring timer. Plans marked interrupted require manual review; do not repeat them. No polling loop. Plans may also originate from spontaneous thoughts.',
    parameters: Type.Object({ operation: Type.Union(['list', 'schedule', 'update', 'cancel'].map(op => Type.Literal(op))),
      continueGoal: Type.Optional(Type.Boolean()), id: Type.Optional(Type.String()), seconds: Type.Optional(Type.Integer({ minimum: 1 })), intent: Type.Optional(Type.String()) }),
    async execute(_, input) {
      const state = await call({ action: 'wakeup', edit: input as WakeEdit })
      return { content: [{ type: 'text' as const, text: JSON.stringify(state) }], details: {} }
    }
  })
}
