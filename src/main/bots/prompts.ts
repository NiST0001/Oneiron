import type { Mind, Stage } from '../../shared/bots'

export function responsibilities(role: Stage, mind: Mind, requestMemory: boolean) {
  if (role === 'understanding') return '结合时间、当前输入和近期对话，说明事实、来源、变化与不确定信息。' +
    (mind.memory ? '按相关性和权重参考召回记录。' : '') + (mind.mood ? '参考当前情绪和状态。' : '')
  const style = (mind.personality ? '以用户设定为先，参考当前情境下的特征和置信度调整表达，左右极对应 -1 和 1。' : '') +
    (mind.mood ? '结合情绪和状态调整回复风格。' : '')
  if (role === 'decision') return '根据理解结果决策和规划任务，说明行动与回复要点。' + style +
    (mind.mood ? '按本轮经历决定是否更新情绪和状态。' : '')
  return '依据决策执行。可直接调用已授权的工具，也可按任务复杂度、上下文占用和并行需求委派工作代理。' + style +
    (requestMemory ? '有长期价值的事实、纠正或遗忘要求可交给记忆代理。' : '')
}

export const BOT_COGNITION_MEMORY_RESPONSIBILITY = '根据长期价值、时效、适用场景与来源提炼事实，为每条记忆填写权重和置信度。'
export const AUTO_MEMORY_INSTRUCTIONS = '按时间顺序检查这批已完成的对话，合并重复信息，区分不同时间的变化。只提炼有长期价值的事实、约定、纠正或遗忘要求。以用户原话和已确认结果为依据，区分事实、推测和计划。闲聊或没有新信息时直接返回 []。有候选事实时，先对照已有记忆，必要时用查找心智记忆工具查重。相同事实跳过，补充或纠正时按已有 ID 更新并保留独有细节，新事实才新增。每条记忆简洁独立，保留时间、条件和来源。'

export const BOT_COGNITION_REFLECTION_RESPONSIBILITIES = {
  understanding: '每轮从第一条记忆出发，对照邻近记忆，标出重复、冗长和冲突，给出精简方案和依据，区分同一经历的复述与独立经历。结合 focus 说明新变化。',
  decision: '每轮核对精简方案与原文，保留独有事实、时间、条件和矛盾，选择信息最全的承接项。按指定范围判断变化并说明依据。',
  action: '每轮落实决策通过的精简方案。已简洁的原样保留，仅合并内容完全覆盖的重复项。按指定格式输出 JSON。'
}
