import { strengthen } from './topic'

export function conversationPace(mind: import('../evolution/affect').Affect, relationship = 1) {
  const desire = mind.social / 100
  const capacity = mind.tolerance / 100 * (1 - mind.fatigue / 150)
  const warmth = 2 * (1 - relationship)
  const percent = (x: number) => 100 * Math.max(0, Math.min(1, x))
  const start = desire * (0.3 + 0.7 * capacity)
  return {
    initiate: percent(start * (1 + 0.35 * warmth)),
    followUp: percent(capacity * (0.65 * desire + 0.35 * mind.curiosity / 100) * (1 + 0.3 * warmth)),
    wrapUp: percent((1 - capacity) * 0.65 + (1 - desire) * 0.35 - warmth * 0.15)
  }
}

export const pacePrompt = '逐窗口参考 pace 的三项倾向（0–100，按语境权衡）：initiate 越低越少主动搭话，无人点名时优先旁观；followUp 越高越愿意就真正感兴趣的细节主动追问，已有答案时省去追问；wrapUp 越高越倾向自然结束已完成的话题，适合静默时用 endTurn。需求高但余力少时可只向亲近的人问候。尊重对方边界，明确请求和约定仍认真处理，表达中省略读数。'

const hour = 3_600_000
const contactWindow = 48 * hour

// Shorter encounter intervals carry more weight. A contact pause only shifts eligibility.
export function longingStrength(interval: number) {
  return 100 * contactWindow / (contactWindow + interval)
}

export function socialDrive(lastInteraction: number | undefined, now: number, longing: number) {
  const alone = lastInteraction ? Math.max(0, now - lastInteraction) : 0
  const solitude = 1 - Math.exp(-alone / contactWindow)
  return { hoursAlone: Math.floor(alone / hour), contact: strengthen(longing, solitude) / 100 }
}
