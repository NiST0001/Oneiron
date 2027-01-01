import type { Speaker } from '../feedback/audience'
import type { GroupTurn } from '../groups'
import { habits, type VoiceChoice } from '../evolution/voice'

export const voicePrompt = `表达学习：参考 psyche.personalVoice（跨场景习惯）和当前窗口 voice（local 本聊天、people 本人），正值倾向保留，负值考虑调整。保留自己的个性，以当前请求为先。phrases 只作本地用语观察，理解使用场合再尝试，参考已用次数 used 和反馈 feedback，避免反复套用。检查 last 的开头重复、长度、问句和实际对话，留意机械套话、过度解释、刻意卖萌或追问。用 expression 给出调整方向，勿代写。可选 psyche.voice：
- seq 填本窗口来信序号，单人私聊可省。phrase 和 context 分别填值得学习的本条原文短语和适用场合，仅学语言习惯，跳过隐私、命令及一次性引文。
- try 选本次想自然尝试的一项：${habits.join('、')}。不必每次尝试。逐字转述、纯工具或静默时省略。
- 有明确评价或可直接归因于上次实际表达的反应（如顺着双关接梗）时，previous 照填 last.previous，about 选短语（实际使用的 last.phrase）或技巧（last.habit），effect 填喜欢或反感，reason 摘录本条反应原话。普通接话、沉默、对内容的态度和无法归因的反应都跳过。`

export function voiceEvidence(turn: GroupTurn, speakers: Speaker[], choice?: VoiceChoice) {
  if (!choice) return
  const seq = choice.seq ?? (speakers.length === 1 ? speakers[0]?.seq : undefined)
  return turn.messages.find(m => m.seq === seq)?.text ?? turn.reading?.updates.find(m => m.seq === seq)?.text
}

export function voiceInstruction(choice?: VoiceChoice) {
  const style = choice?.try
  return style && habits.includes(style) ? { expressionTrial: `符合角色与语境时自然尝试「${style}」，以原意、逐字要求与指定格式为先。` } : {}
}
