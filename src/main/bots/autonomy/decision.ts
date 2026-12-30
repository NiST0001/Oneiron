export type Activity = {
  mode?: 'silent' | 'now' | 'later'
  intent?: string
  seconds?: number
  goalId?: string
  target?: 'private'
}

type Choice = { kind: 'silent' }
  | { kind: 'now'; privateOnly: boolean; intent: string; goalId?: string }
  | { kind: 'later'; seconds: number; intent: string; goalId?: string }

export function decideActivity({ activity, speak, endTurn }: {
  activity?: Activity; speak?: boolean; endTurn?: boolean
}, scheduled = false): Choice {
  const silent = { kind: 'silent' } as const
  if (endTurn || activity?.mode === 'silent') return silent
  if (activity === undefined || (!scheduled && speak === true && activity?.mode === undefined && !activity?.target)) {
    // Legacy reflections chose speech directly; a wake already has its own intent.
    if (scheduled || speak === true) return { kind: 'now', privateOnly: !scheduled, intent: '' }
    return silent
  }
  if (!activity) return silent
  const { mode, seconds, target, goalId } = activity
  if (activity.intent !== undefined && typeof activity.intent !== 'string') return silent
  const intent = activity.intent?.trim() ?? ''
  const goal = goalId ? { goalId } : {}
  if (target !== undefined) {
    return !scheduled && target === 'private' && mode === 'now' && seconds === undefined && speak !== false
      ? { kind: 'now', privateOnly: true, intent, ...goal } : silent
  }
  if (speak === true) return silent
  if (mode === 'now' && seconds === undefined && (scheduled || intent)) {
    return { kind: 'now', privateOnly: false, intent, ...goal }
  }
  if ((mode === 'later' || (mode === undefined && speak === false)) && intent &&
      seconds !== undefined && Number.isSafeInteger(seconds) && seconds > 0) {
    return { kind: 'later', seconds, intent, ...goal }
  }
  return silent
}

export function activityPrompt(canSpeak: boolean, canUseTools: boolean, scheduled = false): string {
  return [
    '在最终方案中加 activity 字段，只选一项。静默填 {"mode":"silent"}。',
    canSpeak && !scheduled && '只想在原私聊发言时填 {"mode":"now","target":"private"}。',
    scheduled ? '立即行动填 {"mode":"now"}，沿本轮方案执行原计划，需要发言时交给行动代理。'
      : canUseTools && '立即行动填 {"mode":"now","intent":"明确目标和下一步"}。',
    canUseTools && '稍后排期填 {"mode":"later","seconds":60,"intent":"明确目标和下一步"}，seconds 为正整数秒，仅排期时填写。'
  ].filter(Boolean).join('')
}
