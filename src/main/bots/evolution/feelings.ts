// Shared between windows: only emotion and cause categories, never dialogue fragments.
const halfLife = { 开心: 3, 惊喜: 1, 失落: 6, 难过: 8, 生气: 2, 紧张: 2, 期待: 12, 安心: 4, 尴尬: 3, 自豪: 6 }
const causes = ['交流', '进展', '挫折', '回忆', '约定', '新发现', '回应比预想热烈', '回应比预想冷淡']
type Feeling = { emotion: keyof typeof halfLife; cause: string; intensity: number }
export interface FeelingState { feelings?: (Feeling & { at: number })[] }

export const feelingPrompt = 'feelings 是仍在持续的感受，允许并存。仅对新体验填 psyche.feelings 数组，每项 {emotion:' +
  Object.keys(halfLife).join('/') + ',cause:' + causes.slice(0, 6).join('/') +
  ',intensity:新增强度1至100}。轻微刺激用小值，已有余波和主动联系预期落差由程序计算。根据关系和场合选 psyche.disclosure 为保留、含蓄或直说，expression 只写选定的外在表现。'

export function lingering(state: FeelingState, at: number) {
  return (state.feelings ?? []).map(row => ({ ...row, at,
    intensity: row.intensity * 0.5 ** (Math.max(0, at - row.at) / (3_600_000 * halfLife[row.emotion])) }))
    .filter(row => row.intensity >= 1)
}

export function addFeeling(state: FeelingState, feeling: Feeling, at: number) {
  if (!feeling || !Object.hasOwn(halfLife, feeling.emotion) || !causes.includes(feeling.cause)
    || !Number.isFinite(feeling.intensity) || feeling.intensity <= 0) return
  const rows = lingering(state, at)
  const { emotion, cause } = feeling
  const prior = rows.find(row => row.emotion === emotion && row.cause === cause)
  const strength = prior?.intensity ?? 0
  const intensity = strength + (100 - strength) * Math.min(1, feeling.intensity / 100)
  state.feelings = [{ emotion, cause, intensity, at }, ...rows.filter(row => row !== prior)]
}

export function feelingView(state: FeelingState, at: number) {
  return lingering(state, at).sort((a, b) => b.intensity - a.intensity)
    .map(({ emotion, cause, intensity }) => ({ emotion, cause, intensity: Math.round(intensity) }))
}

export function expressionGuide(choice: unknown) {
  if (choice === '保留') return '保留内心感受，只回应当前话题。'
  if (choice === '含蓄') return '用语气和措辞自然流露感受，省去心理解释。'
  if (choice === '直说') return '可以直接说出本次愿意分享的感受。'
}
