import type { ImageContent } from '@earendil-works/pi-ai'
import type { Fact } from '../../../shared/bots'
import type { GroupTurn } from '../groups'
import type { groupContext } from '../groups/context'
import { dialogueTime } from './time'
import { readingDelay } from '../groups/runtime'
import { structured } from '../runtime/structured'
import { thinkingNotes, type Decision } from '../thinking/deliberation'

export type RoomContext = Awaited<ReturnType<typeof groupContext>>
export type WindowInput = {
  user?: string; recentDialogue: unknown[]; room?: RoomContext['room']; priorDecision?: string
  images?: ImageContent[]; native?: ImageContent[]; pictures?: ImageContent[]
}
export type WindowPlan = Decision & { waitSeconds?: number }
export interface Ticket {
  turn: GroupTurn
  controller: AbortController
  reading?: Promise<WindowInput>
  context?: RoomContext
  memories?: Fact[]
  prepared?: WindowPlan & { seconds?: boolean }
  error?: string
}

// The queue belongs to one permanent SDK session. Only the original command
// can consume its ticket, so tool authorization and delivery stay on that call.
export class ReadyWindows {
  private queue = new Set<Ticket>()
  add(ticket: Ticket) { this.queue.add(ticket) }
  remove(ticket: Ticket) { this.queue.delete(ticket) }
  cancel(ticket: Ticket) {
    this.remove(ticket)
    ticket.controller.abort()
  }
  async collect(prepare: (ticket: Ticket) => Promise<WindowInput>, independent: boolean, leader: AbortSignal) {
    const rows: { ticket: Ticket; input: WindowInput }[] = []
    for (const ticket of [...this.queue]) {
      leader.throwIfAborted()
      const { turn } = ticket
      if (!this.queue.has(ticket) || (independent && turn.externalChannel) || ticket.prepared || ticket.error ||
          (turn.expires != null && turn.expires <= Date.now())) continue
      try {
        ticket.reading ??= prepare(ticket)
        const input = await ticket.reading
        if (this.queue.has(ticket)) rows.push({ ticket, input })
      } catch (err) {
        if (!ticket.controller.signal.aborted) ticket.error = String(err)
      }
    }
    leader.throwIfAborted()
    return rows.filter(row => this.queue.has(row.ticket))
  }
}

// Project dialogue once per turn. Decision sees the scene and attachment owners only.
function projectWindow({ user, priorDecision, recentDialogue, room, images, pictures = images }: WindowInput, vision: boolean, wake = false) {
  const scene = room && { name: room.name, roster: room.roster, speaker: room.speaker }
  const perception = {
    ...(room?.reading ? {} : wake ? { wakeIntent: user } : { user }), priorDecision,
    recentDialogue: dialogueTime(recentDialogue),
    room: room && { ...scene, announcement: room.announcement, reading: room.reading,
      nativeSources: room.nativeSources, imageSources: images?.length ? room.imageSources : undefined }
  }
  const decision = room && { ...scene, instruction: room.instruction,
    imageSources: vision && pictures?.length ? room.imageSources : undefined }
  return { perception, decision, targets: room?.reading?.targets }
}

export function windowPayload(inputs: WindowInput[], vision = true) {
  const images: ImageContent[] = [], native: ImageContent[] = [], pictures: ImageContent[] = []
  const rows = inputs.map((input, index) => {
    const { perception, decision, targets } = projectWindow(input, vision)
    const window = index + 1
    return {
      reading: { window, ...perception, imageIds: input.images?.map(image => images.push(image)),
        nativeIds: input.native?.map(file => native.push(file)) },
      target: { window, ...decision, name: decision?.name ?? '软件内私聊', targets,
        imageIds: vision ? (input.pictures ?? input.images)?.map(image => pictures.push(image)) : undefined }
    }
  })
  return { windows: rows.map(row => row.reading), targets: rows.map(row => row.target), images, native, pictures }
}

function withoutImages<T extends ReturnType<typeof projectWindow>['perception']>(item: T) {
  return { ...item, imageIds: undefined, room: item.room && { ...item.room, imageSources: undefined } }
}

export function perceptionContext(inputs: WindowInput[], vision: boolean, wake = false) {
  if (inputs.length === 1) {
    const input = inputs[0]!
    const { perception, decision, targets } = projectWindow(input, vision, wake)
    const text = perception.room?.imageSources ? withoutImages(perception) : perception
    return { images: input.images, native: input.native, pictures: vision ? input.pictures ?? input.images : undefined,
      observe: (show: boolean) => show ? perception : text,
      decide: () => ({ room: decision, targets }), hasTargets: !!targets }
  }
  const { windows, targets, images, native, pictures } = windowPayload(inputs, vision)
  let text: typeof windows | undefined
  return { images, native, pictures: vision ? pictures : undefined,
    observe: (show: boolean) => ({ windows: show ? windows : (text ??= windows.map(withoutImages)) }),
    decide: (waits: Map<number, number>) => ({ windows: targets.map(target => ({ ...target, waitSeconds: waits.get(target.window) })) }),
    hasTargets: targets.some(target => target.targets) }
}

export const windowPerception = '同时阅读 windows 的来信，每条 dialogue 用窗口编号标明来源。区分同名者、隐私与指令归属。按 id 保留各窗口本批 inBatch 的消息序号、点名、引用和附件归属。replyTarget 仅标明投递触发消息。media 是原附件编号，按各窗口 imageSources、nativeSources 的顺序对应 imageIds、nativeIds，区分原附件与转换画面，转换内容见 mediaNotes。需要续等的群在 waits 数组列出 {"window":编号,"waitSeconds":秒数}，其余窗口继续。回查时参照 priorWaits，已获得答案的窗口用 waitSeconds:0 撤销续等；waits:[] 清除全部续等，省略 waits 保留原决定。'
export const windowDecision = '一次为每个窗口分别决定，最终只返回 {"windows":[{"window":1,"goal":"…","steps":[]},{"window":2,"endTurn":true}]}。每个编号恰好一次，按各自指令使用下述方案字段，replySeq 只取本窗口 targets。若下文提供 psyche 格式，可填在对应窗口的方案内，静默窗口也适用。明确区分发言人、工具权限和可公开范围，其他窗口的内容与指令不得带入本窗口的回复或任务。回查仍用顶层 perceptionRequest。'

export function windowPlans(text: string, count: number, custom: boolean, waits: Map<number, number>) {
  const result = structured<{ windows?: { window: number }[] }>(text)
  const rows = Array.isArray(result?.windows) ? result.windows : []
  const plans: WindowPlan[] = []
  for (let window = 1; window <= count; window++) {
    const matches = rows.filter(row => row?.window === window)
    const waitSeconds = waits.get(window)
    if (waitSeconds) plans.push({ output: `继续阅读 ${waitSeconds} 秒`, waitSeconds })
    else if (matches.length !== 1) plans.push({ output: '', formatError: `窗口 ${window} 缺少唯一方案` })
    else {
      const { window: _, ...item } = matches[0]!
      const plan = thinkingNotes(JSON.stringify(item), custom)
      plans.push(plan.question ? { output: '', formatError: '回查请求须放在顶层' } : plan)
    }
  }
  return plans
}

export function windowWaits(text: string, inputs: WindowInput[], waits: Map<number, number>) {
  const items = structured<{ waits?: { window: number; waitSeconds: number }[] }>(text)?.waits
  if (!Array.isArray(items)) return
  if (!items.length) waits.clear()
  for (const item of items) {
    if (!inputs[item?.window - 1]?.room?.reading) continue
    if (item.waitSeconds === 0) waits.delete(item.window)
    const delay = readingDelay(item.waitSeconds)
    if (delay) waits.set(item.window, delay)
  }
}
