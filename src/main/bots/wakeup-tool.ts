import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel, WakeEdit } from '../../shared/bots'
import { ONEIRON_TOOLS } from '../../shared/capabilities'

export const wakeupGuidance = `任务需要等待、延后处理或持续跟进时，主动考虑用 ${ONEIRON_TOOLS.wakeup} 安排下次检查，无需等用户再次提醒。先用 list 核对已有计划。同一任务优先用 update 调整，缺少计划时用 schedule 指定等待秒数和唤醒意图，写清目标、当前进度和下一步。任务完成或取消后，用 cancel 清理该任务多余的计划。`

export function wakeupTool(call: BotChannel, enabled: () => boolean) {
  return defineTool({
    name: ONEIRON_TOOLS.wakeup, label: '自主唤醒',
    prepareLoadout: () => enabled() ? {} : { hiddenDeclarations: [ONEIRON_TOOLS.wakeup] },
    description: 'Manage your own one-shot wakeups. list returns settings and pending plans with id and Unix milliseconds at. schedule requires seconds from now and a self-contained intent (goal, progress, next action). update by id changes seconds or intent; cancel by id. Proactively schedule follow-ups for delayed work or pending results, including from a wake. List first, update matching plans, and cancel obsolete plans for this task when finished. No polling loop. Separate from reflection.',
    parameters: Type.Object({ operation: Type.Union(['list', 'schedule', 'update', 'cancel'].map(op => Type.Literal(op))),
      id: Type.Optional(Type.String()), seconds: Type.Optional(Type.Integer({ minimum: 1 })), intent: Type.Optional(Type.String()) }),
    async execute(_, input) {
      const state = await call({ action: 'wakeup', edit: input as WakeEdit })
      return { content: [{ type: 'text' as const, text: JSON.stringify(state) }], details: {} }
    }
  })
}
