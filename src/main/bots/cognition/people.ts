import type { BotOperation, Mind, PeopleUpdate } from '../../../shared/bots'

export type Observation = Extract<BotOperation, { action: 'people' }>
export type Link = NonNullable<PeopleUpdate['links']>[number]
export interface Person {
  id: string; name: string; aliases: string[]; identity?: string; impression?: string; expectation?: string
  met: boolean; lastMention?: number; lastInteraction?: number
}
export interface PersonEvent { at: number; ids: string[]; text: string; source: Observation['source'] }
export interface PeopleOwner { name: string; userName?: string }

export function peopleFormat(mind: Mind, reflection = false) {
  return '可选字段 contacts:{people:[{id,name,aliases:字符串数组,identity,impression,expectation,event,met}]}。' +
    'self 是智能体，user 是当前对话者，仅凭明确自称或介绍填写姓名。第三人沿用提供的 id；新人物用临时 id，明确同名异人用 distinct: 开头。' +
    '只记录有依据的变化。身份、称呼、主观印象、待解决问题或期待、共同经历分别填写。拟介绍只算听说，met 仅表示智能体已实际认识此人。' +
    (mind.network ? 'contacts 内另可给 links:[{from,to,label,status,familiarity,trust,feeling,event}]，端点用人物 id，每个方向维护一条综合关系。拟介绍用 self 到被介绍者的 proposed，介绍人到被介绍者注明介绍意向。转述 reported，已证实 confirmed，解除 ended。熟悉、信任和情感用有依据的短语，未知省略。' : '') +
    (reflection ? 'contacts 需附 memoryId，引用本组一条原记忆；只补充已有人物的主观印象和已有关系的态度，保留较新的事实。' : '仅依据本轮用户原话更新，避免将假设、角色扮演或自己的推测记成事实。')
}
