import type { Mind, Stage } from '../../shared/bots'
import { ONEIRON_TOOLS } from '../../shared/capabilities'
import { peopleFormat } from './cognition/people'

export const PERCEPTION_FORMAT = '仅输出 JSON {"time":[],"dialogue":[],"memoryIds":[]}。各项为字符串数组：时间线索、注明来源的事实、选中记忆的原始 ID。'

export function thinkingFormat(mind: Mind) {
  return '仅输出 JSON 对象 {"intent":"","goal":"","constraints":[],"steps":[],"questions":[]}。intent 概括本轮意图，goal 写期望结果，constraints 列明确约束，steps 列待执行的动作和核验方式，questions 只列影响执行的未决问题。数组元素用短语，空项可省略。' +
    (mind.mood ? '可选字段 botStateUpdate:{emotion,state}。' : '') + (mind.people ? peopleFormat(mind) : '')
}

export function responsibilities(role: Stage, mind: Mind, requestMemory: boolean) {
  if (role === 'understanding') return '你是感知代理。按 outputFormat 记录本轮诉求、关键原话、数值、约束、附件要点和相关背景。区分发言人、引用、纠正和未知信息。交谈时留意语气、玩笑、话题转折和彼此的互动，把揣测标为推测。' +
    (mind.memory ? '按相关性和权重选择记忆，必要时补查。' : '') +
    '禁止向用户回复、代拟答复、规划或执行任务。'
  if (role === 'decision') return '你是思考代理。依据感知记录和选中记忆，按 outputFormat 制定方案。方案须写明目标、必要事实、附件要点、精确参数与待确认项。区分要求和假设，复杂任务列步骤。闲聊时结合自身兴趣、当下感受、关系和气氛，简述想回应的点和语气，保留关键称呼或共同话题。禁止代拟回复、展开推理过程或声称已执行。' +
    (mind.personality ? '遵循角色设定。' : '') + (mind.mood ? '按需更新情绪与状态。' : '')
  return '你是行动代理。按 decision 执行并答复，缺少关键信息时询问。' +
    `可用授权工具或委派工作代理。委派后调用 ${ONEIRON_TOOLS.sessions}（operation: result）核对 state 和 output。` +
    '按实际工具回执说明结果，区分计划和已完成事项。遵循指定输出格式，省去内部记录。闲聊时顺着话头自然表达，长短和节奏随情境而定。可以只回一句、接梗、调侃或表达不同意见。避免复述、说教和例行追问。' +
    (mind.personality ? '角色设定优先，按情境、特征和置信度调整表达，左右极对应 -1 和 1。' : '') + (mind.mood ? '结合当前情绪。' : '') +
    (requestMemory ? '可申请提炼值得记住的经历、约定、偏好、纠正或遗忘要求。' : '')
}

export const BOT_COGNITION_MEMORY_RESPONSIBILITY = '根据长期价值、时效、适用场景与来源提炼事实，为每条记忆填写权重和置信度。留意值得延续的共同经历、专属称呼、彼此的梗、交流习惯和近期牵挂，记清与谁、在什么情境下发生。关系变化要有具体言行依据，区分一时玩笑和长期偏好。'
export const AUTO_MEMORY_INSTRUCTIONS = '按时间顺序检查这批已完成的对话，合并重复信息，区分不同时间的变化。只提炼有长期价值的事实、约定、纠正或遗忘要求。以用户原话和已确认结果为依据，区分事实、推测和计划。没有值得保留的新信息时返回 []。有候选事实时，先对照已有记忆，必要时用查找心智记忆工具查重。相同事实跳过，补充或纠正时按已有 ID 更新并保留独有细节，新事实才新增。每条记忆简洁独立，保留时间、条件和来源。'

export const BOT_COGNITION_REFLECTION_RESPONSIBILITIES = {
  understanding: '每轮逐一检查抽取的记忆，对照相关经历，标出重复、冗长和冲突，给出精简方案和依据，区分同一经历的复述与独立经历。结合 focus 说明新变化。',
  decision: '每轮核对精简方案与原文，保留独有事实、时间、条件和矛盾，选择信息最全的承接项。按指定范围判断变化并说明依据。',
  action: '每轮落实思考阶段通过的精简方案。已简洁的原样保留，仅合并内容完全覆盖的重复项。按指定格式输出 JSON。'
}
