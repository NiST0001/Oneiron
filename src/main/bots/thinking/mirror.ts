import type { Speaker } from '../feedback/audience'
import type { FeedbackState } from '../feedback/responses'

export interface Mirror { image: string; adjustment: string }
interface Impression extends Mirror { person: string; room?: string; replyId: string; at: number }
export interface MirrorState { mirrors?: Impression[] }

export const mirrorPrompt = 'mirror 是自己猜测在对方眼中的样子。仅当本轮对方的言行提供新依据时，用 psyche.mirror:{image:我在对方眼中可能是什么样,adjustment:下次可怎样调整表达} 更新，沿 psyche.seq 选择发言人。区分自己的意图和给人的感受，结合实际回应 comparison 修正猜测。猜测只供调整分寸，避免替对方下结论。'

export function reflectImage(state: MirrorState, speaker: Speaker, proposal: Mirror, now: number) {
  const { person, room, replyId, at = now } = speaker
  const image = typeof proposal.image === 'string' && proposal.image.trim()
  const adjustment = typeof proposal.adjustment === 'string' && proposal.adjustment.trim()
  if (!replyId || !image || !adjustment) return
  const prior = state.mirrors?.find(item => item.person === person && item.room === room)
  if (prior && (prior.replyId === replyId || prior.at > at)) return
  state.mirrors = [{ person, room, replyId, at, image, adjustment }, ...(state.mirrors ?? []).filter(item => item !== prior)]
}

export function mirrorView(state: MirrorState & { responses?: FeedbackState }, speaker: Speaker) {
  const local = (row: { person: string; room?: string }) => row.person === speaker.person && row.room === speaker.room
  const mirror = state.mirrors?.find(local)
  const comparison = state.responses?.find(row => local(row) && row.comparison)?.comparison
  return { ...(mirror && { mirror: { image: mirror.image, adjustment: mirror.adjustment, at: mirror.at } }),
    ...(comparison && { comparison }) }
}
