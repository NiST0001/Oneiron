import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { Bot, BotChannel, Fact } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { avatarTool } from './avatar-tool'
import { manageGuidance, manageTool } from '../channels/manage-tool'
import { outreachGuidance, outreachTool } from '../channels/outreach'
import { channelReadGuidance, channelReadTool } from '../channels/read-tool'
import { replyGuidance } from '../channels/replies'
import { blockSenderTool, connectionTool, channelChatTool, replyImageTool } from '../channels/tool'
import { relationshipGuidance, type relationshipTool } from './relationship-tool'
import type { GroupTurn } from '../groups'
import { groupGuidance, groupTool } from '../groups/tool'
import type { pluginDispatcher } from '../plugins'
import { memoryPolicy } from '../feedback/memory-policy'
import { wakeupGuidance, wakeupTool } from './wakeup-tool'
import type { managedSessions } from './workers'

interface BotTools {
  call: BotChannel
  social: BotChannel
  planActivity: BotChannel
  profile: () => Bot
  currentTurn: () => GroupTurn | undefined
  channelTurn: () => string | undefined
  plugin: ReturnType<typeof pluginDispatcher>['tool']
  cognition?: {
    recall: (query: string) => Promise<Fact[]>
    request: (task: string) => void
    relationships: ReturnType<typeof relationshipTool>
    sessions: ReturnType<typeof managedSessions>['tool']
  }
}

function cognitiveTools(profile: BotTools['profile'], { recall, request: enqueue, relationships, sessions }: NonNullable<BotTools['cognition']>) {
  const search = defineTool({ name: ONEIRON_TOOLS.memorySearch, label: '查找心智记忆',
    prepareLoadout: () => !memoryPolicy(profile()).enabled ? { hiddenDeclarations: [ONEIRON_TOOLS.memorySearch] } : {},
    description: '查找与问题相关的长期记忆，返回内容、权重、置信度和记忆 ID。',
    parameters: Type.Object({ query: Type.String() }), async execute(_id, { query }) {
      const items = memoryPolicy(profile()).available ? await recall(query) : []
      return { content: [{ type: 'text' as const, text: JSON.stringify(items) }], details: {} }
    } })
  const request = defineTool({ name: ONEIRON_TOOLS.memoryRequest, label: '整理心智记忆',
    prepareLoadout: () => memoryPolicy(profile()).canRequest ? {} : { hiddenDeclarations: [ONEIRON_TOOLS.memoryRequest] },
    description: 'Request an independent memory task after the current response. Describe the facts to remember, refine or forget.',
    parameters: Type.Object({ task: Type.String() }), async execute(_id, { task }) {
      const { enabled, modelMemory, available } = memoryPolicy(profile())
      if (!enabled) throw new Error('长期记忆已关闭')
      if (!modelMemory) throw new Error('模型主动提炼已关闭')
      if (!available) throw new Error('请先配置嵌入模型')
      enqueue(task)
      return { content: [{ type: 'text' as const, text: '已登记本轮记忆任务。' }], details: {} }
    } })
  return [search, request, relationships, sessions]
}

export function botTools({ call, social, planActivity, profile, currentTurn, channelTurn, plugin, cognition }: BotTools) {
  const oneBotTurn = () => {
    const turn = currentTurn()
    return turn?.channelProvider === 'onebot11' && turn.externalChannel ? turn.id : undefined
  }
  return [
    groupTool(social, () => {
      const turn = currentTurn()
      return turn?.externalChannel ? undefined : turn
    }),
    replyImageTool(social, oneBotTurn), channelChatTool(social, oneBotTurn),
    channelReadTool(call), outreachTool(social),
    manageTool(social, () => {
      const turn = currentTurn()
      return !!turn?.externalChannel && !turn.channelOwner
    }),
    connectionTool(social, channelTurn), blockSenderTool(call, channelTurn), avatarTool(call),
    wakeupTool(planActivity, () => !!profile().wakeup?.enabled), plugin,
    ...(cognition ? cognitiveTools(profile, cognition) : [])
  ]
}

export function toolGuidance(active: readonly string[], scene: 'private' | 'wakeup', wakeEnabled = true) {
  const relationship = active.includes(ONEIRON_TOOLS.relationship) && relationshipGuidance
  const wakeup = wakeEnabled && active.includes(ONEIRON_TOOLS.wakeup) && wakeupGuidance
  return [
    ...(scene === 'private' ? [replyGuidance, relationship, wakeup] : [wakeup, relationship]),
    active.includes(ONEIRON_TOOLS.group) && groupGuidance,
    active.includes(ONEIRON_TOOLS.channelRead) && channelReadGuidance,
    active.includes(ONEIRON_TOOLS.channelManage) && manageGuidance,
    active.includes(ONEIRON_TOOLS.outreach) && outreachGuidance
  ].filter(Boolean).join('\n')
}
