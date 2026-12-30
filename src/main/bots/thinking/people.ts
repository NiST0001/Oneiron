import type { BotOperation, Mind, PeopleUpdate } from '../../../shared/bots'

export type Observation = Extract<BotOperation, { action: 'people' }>
export type Link = NonNullable<PeopleUpdate['links']>[number]
export interface Person {
  id: string; name: string; aliases: string[]; identity?: string; impression?: string; expectation?: string
  named?: boolean; met: boolean; lastMention?: number; lastInteraction?: number
}
export interface PersonEvent { at: number; ids: string[]; text: string; source: Observation['source'] }
export interface PeopleOwner { name: string; userName?: string }
export interface RelationshipReceipt {
  people: string[]
  links: [string, string][]
  profiles?: { id: string; personId: string; name?: string; previousName?: string }[]
  skipped?: ({ id: string; reason: string } | { from: string; to: string; reason: string })[]
  reason?: string
}
export const profileText = (value: unknown) => typeof value === 'string' ? value.trim() : ''

export { isPeerId, memoryPeers, recentLinkPeers } from './identity'

export const historyPageSize = 20
export function displayName(owner: PeopleOwner, id: string, name: string, named = false) {
  if (named) return name
  return id === 'self' ? owner.name : id === 'user' ? owner.userName?.trim() || name : name
}

export const socialPerception = '留意称呼、互动和态度的变化，指出具体言行及其来源，区分玩笑、转述与实际经历。'
export const socialDecision = '对照 contacts，依据实际言行主动判断是否需要新增人物、修正印象或记录重要经历。'
export const relationshipDecision = '结合双方各自的言行，独立评估每个方向的熟悉度、信任和情感。根据实际经历建立、深化、修正或结束关系。'
export const reassessment = '遇到足以改变原判断的证据，可在对应人物或关系项的 reassessment 写明依据，给出新的 impression 或 familiarity、trust、feeling。旧闻、重复经历和推测只供参考，保留较新事实与关系状态。'

export function peopleFormat(mind: Mind, reflection = false) {
  return '可选字段 contacts:{people:[{id,name,aliases:字符串数组,identity,impression,expectation,event,met}]}。' +
    'self 是智能体，user 仅指本机用户。外部渠道发言者逐字沿用来源的 channel: 编号，群成员沿用 bot: 编号，同名也分开。可按明确自称、介绍或改名要求修订已有档案，name 设置主称呼（可用已有别名），aliases 补充别名。self、user 的档案称呼与软件配置独立。已知人物沿用提供的 id；新人物用临时 id，明确同名异人用 distinct: 开头。' +
    '只记录有依据的变化。身份、称呼、主观印象、待解决问题或期待、共同经历分别填写。拟介绍只算听说，met 仅表示智能体已实际认识此人。' +
    (mind.network ? 'contacts 内另可给 links:[{from,to,label,status,familiarity,trust,feeling,event}]，端点用人物 id，跨聊天修改已有档案须用完整编号，关系端点沿本轮名单，每个方向维护一条综合关系。拟介绍用 self 到被介绍者的 proposed，介绍人到被介绍者注明介绍意向。转述 reported，已证实 confirmed，解除 ended。熟悉、信任和情感用有依据的短语，未知省略。' : '') +
    (reflection ? reassessment + '主动发现原记忆明确提及、档案遗漏的人物和联系。contacts 需附 memoryId 引用本组原记忆，新渠道及群成员编号取该条原文，已有档案沿用已知完整编号；多条证据可按 memoryId 各给一个独立的 contacts 对象，组成数组。' : '区分事实、假设、角色扮演和推测，依据对话中的实际发言和已确认事实更新。')
}
