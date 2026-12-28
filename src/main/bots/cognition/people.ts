import type { BotOperation, Mind, PeopleUpdate } from '../../../shared/bots'

export type Observation = Extract<BotOperation, { action: 'people' }>
export type Link = NonNullable<PeopleUpdate['links']>[number]
export interface Person {
  id: string; name: string; aliases: string[]; identity?: string; impression?: string; expectation?: string
  met: boolean; lastMention?: number; lastInteraction?: number
}
export interface PersonEvent { at: number; ids: string[]; text: string; source: Observation['source'] }
export interface PeopleOwner { name: string; userName?: string }

export const isPeerId = (id: string) => id.startsWith('channel:') || id.startsWith('bot:')

// Only complete speaker IDs in the cited memory count as evidence.
export function memoryPeers(content: string) {
  return [...new Set(content.match(/(?<![\w%:-])(?:channel:(?:[\w%.~-]+:){2,4}[\w%~-]+(?:\.[\w%~-]+)*|bot:[\w-]+)(?![\w%:-])/g))]
}

// Only the runtime's speaker metadata grants access to other relationship endpoints.
export function recentLinkPeers(recent: readonly { id: string }[]) {
  return [...new Set(recent.map(line => line.id).filter(isPeerId))]
}

export const socialPerception = '留意称呼、互动和态度的变化，指出具体言行及其来源，区分玩笑、转述与实际经历。'
export const socialDecision = '对照 contacts 主动判断是否需要新增人物、修正印象或记录重要经历。只交付有依据的变化。'
export const relationshipDecision = '分别评估每个方向的熟悉度、信任和情感。根据实际经历建立、深化、修正或结束关系，勿用自己的感受推断对方态度。'
export const reassessment = '遇到足以改变原判断的证据，可在对应人物或关系项的 reassessment 写明依据，给出新的 impression 或 familiarity、trust、feeling。旧闻、重复经历和推测只供参考，保留较新事实与关系状态。'

export function peopleFormat(mind: Mind, reflection = false) {
  return '可选字段 contacts:{people:[{id,name,aliases:字符串数组,identity,impression,expectation,event,met}]}。' +
    'self 是智能体，user 仅指本机用户。外部渠道发言者逐字沿用来源的 channel: 编号，群成员沿用 bot: 编号，同名也分开。仅凭明确自称或介绍填写姓名。已知人物沿用提供的 id；新人物用临时 id，明确同名异人用 distinct: 开头。' +
    '只记录有依据的变化。身份、称呼、主观印象、待解决问题或期待、共同经历分别填写。拟介绍只算听说，met 仅表示智能体已实际认识此人。' +
    (mind.network ? 'contacts 内另可给 links:[{from,to,label,status,familiarity,trust,feeling,event}]，端点用人物 id，近期对话中其他群的发言者仅可作为关系端点，每个方向维护一条综合关系。拟介绍用 self 到被介绍者的 proposed，介绍人到被介绍者注明介绍意向。转述 reported，已证实 confirmed，解除 ended。熟悉、信任和情感用有依据的短语，未知省略。' : '') +
    (reflection ? reassessment + '主动发现原记忆明确提及、档案遗漏的人物和联系。contacts 需附 memoryId 引用本组原记忆，渠道及群成员编号只取该条原文；多条证据可按 memoryId 各给一个独立的 contacts 对象，组成数组。' : '仅依据所给对话的发言和已确认事实更新，避免将假设、角色扮演或自己的推测记成事实。')
}
