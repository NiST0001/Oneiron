import { reflectionInterval } from '../autonomy/reflection-cycle'
import type { Cue } from '../autonomy/cues'
import { strengthen } from '../thinking/topic'
import { retention } from './decay'

// Shared between windows: only emotion and cause categories, never dialogue fragments.
const halfLife = { 开心: 3, 惊喜: 1, 失落: 6, 难过: 8, 生气: 2, 紧张: 2, 期待: 12, 安心: 4, 尴尬: 3, 自豪: 6 }
const causes = ['交流', '进展', '挫折', '回忆', '约定', '新发现', '回应比预想热烈', '回应比预想冷淡']
export type Feeling = { emotion: keyof typeof halfLife; cause: string; intensity: number }
export interface FeelingState {
  feelings?: (Feeling & { at: number })[]
  feelingPressure?: { at: number; revision: number; due?: number }
}

export const feelingPrompt = 'feelings 是仍在持续的感受，允许并存。仅对新体验填 psyche.feelings 数组，每项 {emotion:' +
  Object.keys(halfLife).join('/') + ',cause:' + causes.slice(0, 6).join('/') +
  ',intensity:新增强度1至100}。轻微刺激用小值，已有余波和主动联系预期落差由程序计算。根据关系和场合选 psyche.disclosure 为保留、含蓄或直说，expression 只写选定的外在表现。' +
  '若愿意向对方表达一项感受，在 psyche.release 填 {emotion,cause,quote}，沿用该感受的情绪和诱因，quote 是准备实际说出的短句。只写愿意公开的原话，表达指令中也写明这句。保留、静默或仅安排活动时省略。'

export function lingering(state: FeelingState, at: number) {
  return (state.feelings ?? []).map(row => ({ ...row, at,
    intensity: row.intensity * retention(Math.max(0, at - row.at), 3_600_000 * halfLife[row.emotion]) }))
    .filter(row => row.intensity >= 1)
}

const threshold = 70, remaining = 50
const combine = (strength: number, added: number) => strengthen(strength, Math.min(1, added / 100))
const pressure = (rows: Feeling[]) => rows.reduce((sum, row) => combine(sum, row.intensity), 0)

export function addFeeling(state: FeelingState, feeling: Feeling, at: number, arm = true) {
  if (!feeling || !Object.hasOwn(halfLife, feeling.emotion) || !causes.includes(feeling.cause)
    || !Number.isFinite(feeling.intensity) || feeling.intensity <= 0) return
  const rows = lingering(state, at)
  const { emotion, cause } = feeling
  const prior = rows.find(row => row.emotion === emotion && row.cause === cause)
  const intensity = combine(prior?.intensity ?? 0, feeling.intensity)
  state.feelings = [{ emotion, cause, intensity, at }, ...rows.filter(row => row !== prior)]

  if (!arm) return
  // Only a new experience can arm a review. A growing backlog can bring it forward.
  const pending = state.feelingPressure
  const previous = pending?.due != null && pressure(rows) >= remaining ? pending.due : undefined
  const load = pressure(state.feelings)
  const delay = reflectionInterval + (100 - load) * 30_000
  const due = load >= threshold ? Math.min(previous ?? Infinity, at + Math.round(delay)) : previous
  if (due != null || pending?.due != null) {
    state.feelingPressure = { at, revision: (pending?.revision ?? 0) + 1, due }
  }
}

export function feelingCues(state: FeelingState, now: number): Cue[] {
  const pending = state.feelingPressure
  if (pending?.due == null) return []
  const rows = lingering(state, Math.max(now, pending.due))
  const strength = pressure(rows)
  if (strength < remaining) return []
  const labels = rows.sort((a, b) => b.intensity - a.intensity).slice(0, 2)
    .map(row => `${row.emotion}（${row.cause}）`)
  return [{ kind: 'feeling', key: String(pending.revision), at: pending.due, strength,
    label: `积累的感受：${labels.join('、')}，可以先在心里梳理` }]
}

export function reviewFeeling(state: FeelingState, cue: Cue): void {
  const pending = state.feelingPressure
  if (cue.kind === 'feeling' && pending && String(pending.revision) === cue.key) {
    state.feelingPressure = { ...pending, due: undefined }
  }
}

export function feelingView(state: FeelingState, at: number) {
  return lingering(state, at).sort((a, b) => b.intensity - a.intensity)
    .map(({ emotion, cause, intensity }) => ({ emotion, cause, intensity: Math.round(intensity) }))
}

export type Expression = Pick<Feeling, 'emotion' | 'cause'> & { quote: string }
export type Relief = Feeling & { at: number }

function ease(state: FeelingState, row: Feeling, amount: number) {
  row.intensity -= Math.min(row.intensity, amount)
  if (state.feelingPressure?.due != null && pressure(state.feelings ?? []) < remaining) {
    state.feelingPressure = { ...state.feelingPressure, due: undefined }
  }
}

// Match the chosen public words, not just a successful action or a disclosure preference.
export function express(state: FeelingState, at: number, proposal: Expression | undefined, disclosure: unknown, text: string) {
  const share = disclosure === '直说' ? 0.4 : disclosure === '含蓄' ? 0.2 : 0
  const quote = typeof proposal?.quote === 'string' && proposal.quote.trim()
  if (!share || !quote || !text.includes(quote)) return
  const row = state.feelings?.find(f => f.emotion === proposal?.emotion && f.cause === proposal.cause)
  if (!row) return
  const intensity = row.intensity * share
  ease(state, row, intensity)
  return { emotion: row.emotion, cause: row.cause, intensity, at }
}

// A welcome can ease only the surviving part of the original experience.
export function welcomed(state: FeelingState, relief: Relief, at: number) {
  const row = state.feelings?.find(f => f.emotion === relief.emotion && f.cause === relief.cause)
  const prior = lingering({ feelings: [relief] }, at)[0]
  if (row && prior) ease(state, row, prior.intensity / 2)
}

export function expressionGuide(choice: unknown) {
  if (choice === '保留') return '保留内心感受，只回应当前话题。'
  if (choice === '含蓄') return '用语气和措辞自然流露感受，省去心理解释。'
  if (choice === '直说') return '可以直接说出本次愿意分享的感受。'
}
