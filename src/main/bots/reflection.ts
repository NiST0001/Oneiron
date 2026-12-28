import { join } from 'node:path'
import { localTime } from './time'
import { memoryPeers, peopleFormat } from './cognition/people'
import type { cognitionContext } from './cognition/store'
import { toolMind } from '../../shared/bots'
import type { Mind, Insight, PeopleUpdate, BotChannel, Fact, MemoryChange, Stage } from '../../shared/bots'
import { writeAtomicJson } from '../atomic-json-file'
import { botReflectionMemorySignature } from './cognition-reflection-schedule'
import { BOT_COGNITION_REFLECTION_RESPONSIBILITIES as prompts } from './prompts'
import { readJson } from './repository'

interface Mood { emotion: string | null; state: string | null }
interface Reflection { recent: string[]; lastReviewAt: number | null; lastMessageAt: number | null }
interface Refinement { keepId: string; content: string; mergeIds: string[] }
type Discovery = PeopleUpdate & { memoryId: string }
interface Review extends Partial<Mood> { contacts?: Discovery | Discovery[]; refinements?: Refinement[]; insights?: Insight[]; message?: string }
const purposes = {
  strategy: '工作经验与策略', preference: '对话者的稳定偏好，区分一次性指令',
  growth: '自身性格与情境差异', values: '从反复取舍归纳价值观，区分临时情绪和指令',
  relationship: '与当前对话者的熟悉程度、共同经历与交流边界',
  awareness: '综合性格、价值观、关系和经历，以第一人称概括自我变化、矛盾和期望'
}
const learning = (m: Mind) => Object.entries(purposes).filter(([key]) => m[key as keyof Mind])
export const reviews = (m: Mind, proactive: boolean) =>
  m.memory && (m.people || m.organize || m.mood || proactive || learning(m).length > 0)

async function refine(call: BotChannel, memories: Fact[], groups: Refinement[]) {
  const merged: string[][] = []
  const remaining = new Map(memories.map(m => [m.id, m]))
  const changes: MemoryChange[] = []
  const sources: Pick<Fact, 'id' | 'revision'>[] = []
  for (const group of groups) {
    const keep = remaining.get(group.keepId)
    const content = group.content?.trim()
    if (!keep || !content) continue
    remaining.delete(keep.id)
    sources.push({ id: keep.id, revision: keep.revision })
    if (content !== keep.content) changes.push({ operation: 'update', id: keep.id, content,
      weight: keep.weight, confidence: keep.confidence })
    const aliases = [keep.id]
    for (const id of group.mergeIds ?? []) {
      const duplicate = remaining.get(id)
      if (!duplicate) continue
      aliases.push(id)
      remaining.delete(id)
      sources.push({ id, revision: duplicate.revision })
      changes.push({ operation: 'forget', id, weight: 0, content: duplicate.content, confidence: duplicate.confidence })
    }
    if (aliases.length > 1) merged.push(aliases)
  }
  if (changes.length) await call({ action: 'commit', changes, sources })
  return merged
}

export function structured<T>(text: string): T | undefined {
  try { return JSON.parse(text.replace(/^```(?:json)?\s*|\s*```$/g, '')) } catch { return undefined }
}

export async function readMood(root: string) {
  const saved = await readJson<Mood | null>(join(root, 'emotion-state.json'), null)
  return { ...saved, emotion: saved?.emotion || '平静', state: saved?.state || '良好' }
}

export function botState(root: string, call: BotChannel) {
  const file = (name: string) => join(root, name + '.json')
  const emotion = () => readMood(root)
  const load = (query: string) => call({ action: 'cognition', query }) as ReturnType<typeof cognitionContext>
  const reflection = () => readJson<Reflection>(file('reflection'), { recent: [], lastReviewAt: null, lastMessageAt: null })
  const saveMood = async (change: Partial<Mood>) => {
    const old = await emotion()
    const next = { emotion: change.emotion || old.emotion, state: change.state || old.state, updatedAt: Date.now() }
    await writeAtomicJson(file('emotion-state'), next)
    return next
  }

  async function review(stage: (role: Stage, prompt: string, input: object) => Promise<string>,
    allowMessage: boolean, publish: (text: string) => void, idle: () => boolean, mind: Mind = toolMind, persona?: string) {
    if (!reviews(mind, allowMessage)) return
    const memories = await call({ action: 'reflect' }) as Fact[]
    if (!memories.length || !idle()) return
    const state = await reflection()
    const signature = JSON.stringify([botReflectionMemorySignature(memories), mind, allowMessage, persona])
    if (state.recent.includes(signature)) return
    const modules = learning(mind)
    const focus = Object.fromEntries(modules)
    const fields = [
      mind.people && peopleFormat(mind, true),
      mind.organize && 'refinements 数组，每项 {keepId, content, mergeIds}，仅用本轮 ID，保留全部独有事实、冲突与时间变化。已简洁则给空数组。',
      mind.mood && '可选字符串 emotion、state。',
      allowMessage && '有时效且有新价值才写 message 主动提醒。',
      modules.length && 'insights 数组，每项 {kind, name, context, summary, reason, sourceIds, left, right, target, impact}。kind 限 focus 的键。沿用已有名称、情境与左右极，通用情境填空串。target 从左 -1 到右 1，impact 为 0~1。仅引用本轮记忆 ID，新项至少两次独立经历。区分反例与情境差异，同义项归一，摘要体现累积趋势。自述和推测仅作背景，禁止循环佐证。'
    ].filter(Boolean).join(' ')
    const query = memories.map(m => m.content).join(' ')
    const { revision, social, strategy, character, contacts } = await load(query)
    const people = mind.people ? { contacts, discovery: '对照人物档案和原文，主动找出遗漏的人物、称呼与身份' +
      (mind.network ? '，梳理谁与谁存在何种关系，区分提议、转述、确认与解除' : '') + '，逐项注明原记忆 ID。' } : {}
    const payload = { ...people, memories, focus, time: localTime(), outputFormat: '仅输出 JSON。' + fields }
    const role = (key: Stage) => mind.organize ? prompts[key] : '每轮根据本组经历完成' +
      ({ understanding: '证据梳理', decision: '判断变化并说明依据', action: '输出指定 JSON' })[key]
    const understanding = await stage('understanding', role('understanding'), { ...people, memories, focus, time: payload.time })
    const context = { ...payload, understanding, ...(social.length && { social }), ...(strategy.length && { strategy }),
      ...(character.length && { character }),
      persona: mind.personality ? persona : undefined, state: mind.mood ? await emotion() : undefined,
      lastMessageAt: allowMessage ? state.lastMessageAt : undefined }
    const decision = await stage('decision', role('decision'), context)
    const raw = await stage('action', role('action'), { ...context, decision })
    const change = structured<Review>(raw)
    if (!change || !idle()) return
    const merged = mind.organize && Array.isArray(change.refinements) ? await refine(call, memories, change.refinements) : []
    if (!idle()) return
    if (mind.mood && (change.emotion || change.state)) await saveMood(change)
    const insights = modules.length && Array.isArray(change.insights) ? change.insights : []
    if (insights.length || merged.length) await call({ action: 'learn', revision, insights, facts: memories, merged })
    if (mind.people && change.contacts && idle()) {
      // The store deduplicates by memory and revision. Submit all its discoveries together.
      const discoveries = Array.isArray(change.contacts) ? change.contacts : [change.contacts]
      for (const fact of memories) {
        const group = discoveries.filter(d => d?.memoryId === fact.id)
        if (!group.length || !idle()) continue
        const peers = memoryPeers(fact.content)
        const update = { people: group.flatMap(d => Array.isArray(d.people) ? d.people : []),
          links: group.flatMap(d => Array.isArray(d.links) ? d.links : []) }
        await call({ action: 'people', update, source: { memory: fact.id, revision: fact.revision, evidenceAt: fact.evidenceAt ?? undefined, ...(peers.length && { peers }) } })
      }
    }
    if (change.message && allowMessage && idle()) {
      publish(change.message)
      state.lastMessageAt = Date.now()
    }
    await writeAtomicJson(file('reflection'), { ...state,
      recent: [...state.recent, signature].slice(-16), lastReviewAt: Date.now() })
  }
  return { emotion, saveMood, review, context: load }
}
