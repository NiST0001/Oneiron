import { validSubagentSetting, type SubagentThinkingLevel as ThinkingLevel } from './subagents'

export interface BotModel { provider: string; id: string }
export type Stage = 'understanding' | 'decision' | 'action'
export interface RoleProfile { model: BotModel | null; thinkingLevel: ThinkingLevel | null }
export const defaultBotWindow = { contextTurns: 32, contextTokens: 128_000 }
/** 0 leaves a child session unbounded. */
export const defaultBotLimits = { stageMaxTurns: 0, workerMaxTurns: 0, reflectionSeedCount: 1, reflectionFanout: 3 }
export const thoughtRangeDefaults = { minMinutes: 10, maxMinutes: 90 }
export type ThoughtRange = typeof thoughtRangeDefaults
export type ThoughtSettings = Partial<ThoughtRange> & { randomness: number; depth: number; moodSwing: number; initiative: number }
export const thoughtDefaults: ThoughtSettings = { ...thoughtRangeDefaults, randomness: 65, depth: 3, moodSwing: 25, initiative: 50 }
export function thoughtRange(settings?: Partial<ThoughtRange>): ThoughtRange {
  const { minMinutes, maxMinutes } = { ...thoughtRangeDefaults, ...settings }
  if (!validSubagentSetting('timeoutMinutes', minMinutes) || !validSubagentSetting('timeoutMinutes', maxMinutes) || minMinutes > maxMinutes) {
    throw new Error('随机思考间隔需为 1–35791 分钟的整数，最短间隔须小于或等于最长间隔')
  }
  return { minMinutes, maxMinutes }
}
export type RecallMode = 'weight' | 'recent' | 'mood' | 'neglected' | 'random'
export const childTurnLimit = (turns: number | undefined) => turns && turns > 0 ? turns : Number.MAX_SAFE_INTEGER
export const toolMind = {
  memory: true, organize: true, strategy: true, preference: true, people: false, network: false,
  personality: false, growth: false, mood: false, values: false, relationship: false, awareness: false
}
export type Mind = typeof toolMind
export type Dimension = 'growth' | 'values' | 'relationship' | 'awareness' | 'preference' | 'strategy'
export interface Insight {
  kind: Dimension; name: string; summary: string; sourceIds: string[]; reason: string
  left?: string; right?: string; target?: number; impact?: number; context?: string
}
export function mindOf(settings: BotSettings): Mind {
  const m = { ...toolMind, ...settings.mind }
  if (!m.people) m.network = false
  if (!m.personality) m.growth = m.values = m.awareness = false
  return m
}
export interface BotSettings {
  mind?: Mind
  persona?: string
  userName?: string
  disabledCapabilities?: string[]
  channelIndependentContext?: boolean
  channelYolo?: boolean
  channelOwners?: string
  contextTurns: number
  contextTokens: number
  /** Turn caps for the bot's own child sessions. Independent of subagent limits. */
  stageMaxTurns: number
  workerMaxTurns: number
  mode: 'direct' | 'cognition'
  mainThinkingLevel: ThinkingLevel | null
  models: Record<Stage, BotModel | null>
  reflection?: 'quiet' | 'proactive'
  reflectionSeedCount?: number
  reflectionFanout?: number
  thoughts?: ThoughtSettings
  autoMemory?: boolean
  /** Older cognition profiles used autoMemory alone, with the two triggers mutually exclusive. */
  modelMemory?: boolean
  thinkingLevels: Record<Stage, ThinkingLevel | null>
  customStages: { enabled: boolean; stages: Record<Stage, { prompt: string; outputSchema: string }> }
  workerProfile: RoleProfile & { mode: 'fixed' | 'auto' }
  memoryProfile: RoleProfile
}
export function botThinkingLevel(settings: BotSettings, role: Stage | 'memory' | 'worker') {
  const { model, thinkingLevel } = role === 'memory' ? settings.memoryProfile : role === 'worker' ? settings.workerProfile
    : { model: settings.models[role], thinkingLevel: settings.thinkingLevels[role] }
  return thinkingLevel ?? (model ? null : settings.mainThinkingLevel)
}
export function botSettings(mode: BotSettings['mode']): BotSettings {
  const stage = () => ({ prompt: '', outputSchema: '' })
  return { mode, thoughts: { ...thoughtDefaults }, channelIndependentContext: false, channelYolo: false, channelOwners: '', ...defaultBotWindow, ...defaultBotLimits, ...(mode === 'cognition' && { autoMemory: true }), mainThinkingLevel: null, models: { understanding: null, decision: null, action: null },
    thinkingLevels: { understanding: null, decision: null, action: null },
    customStages: { enabled: false, stages: { understanding: stage(), decision: stage(), action: stage() } },
    workerProfile: { mode: 'fixed', model: null, thinkingLevel: null }, memoryProfile: { model: null, thinkingLevel: null } }
}
export type Embedding = {
  identifier: string; modelRevision: string; dimensions?: number
  profile?: string // Older memory-models.json files stored the preset instead of the width.
} & ({ port: number; provider?: never } | { provider: string; port?: never })
export interface DailyCollection { enabled: boolean; localTime: string }
export const dailyDefault: DailyCollection = { enabled: false, localTime: '03:00' }
export interface WakePlan { id: string; at: number; intent: string; updatedAt?: number; progress?: string; interrupted?: boolean; previousId?: string }
export interface WakeSettings { enabled: boolean; quietStart: string; quietEnd: string }
export interface PlanReview {
  id: string; evidence?: string; tool?: string; target?: string; progress?: string; stageMet?: boolean
}
export interface WakeEdit { operation: 'list' | 'schedule' | 'update' | 'cancel' | 'complete'; review?: PlanReview; expected?: WakePlan; id?: string; seconds?: number; intent?: string; continueGoal?: boolean }
export interface BotDraft {
  avatar?: string | null
  wakeup?: WakeSettings & { plans?: WakePlan[]; edit?: WakeEdit; next?: WakePlan }
  maintenance?: DailyCollection
  autoSoul?: boolean
  projects?: string[]
  name: string; description: string; instructions: string; tools: string[]; model: BotModel
  settings: BotSettings; rule: string; soul?: string; embedding: Embedding | null; pluginIds?: string[]
}
export interface Bot extends BotDraft {
  /** Private conversation only; resolved from the permanent session's model preference. */
  conversationModel?: BotModel
  soul: string; botId: string; organizationId: string; workspaceBindingId: string; status: 'active' | 'archived'
  lastCollectionDay?: number | null
  cwd: string; sessionId: string | null; sessionPath: string | null
}
export interface Fact {
  id: string; content: string; weight: number; confidence: number; revision: number; evidenceAt?: number | null
}
export type MemoryChange = { operation: 'remember' | 'update' | 'forget'; id?: string; content: string; weight: number; confidence: number }
export interface BotTurnEntry { id: string; time?: number; peers?: string[]; linkPeers?: string[]; parentId: string | null; role: 'user' | 'assistant'; text: string; error?: 'assistant-error' }
export interface BotRun {
  channelTurn?: string
  role: Stage | 'wakeup' | 'memory' | 'worker' | 'daily' | 'retain'
  model: BotModel | null
  thinkingLevel?: string | null
  session?: string
  runId?: string
  reflection?: boolean
  started: number
  ended?: number
  status: 'running' | 'completed' | 'failed' | 'aborted' | 'disconnected'
  tokens?: number
  usage?: { input: number; output: number; cacheRead: number; cacheWrite: number }
  tools?: { at: number; label: string }[]
  task?: string
  output?: string
  error?: string
}
export interface PeopleUpdate {
  people?: { id: string; name?: string; aliases?: string[]; identity?: string; impression?: string; expectation?: string;
    event?: string; reassessment?: string; met?: boolean }[]
  links?: { from: string; to: string; label: string; status: 'proposed' | 'reported' | 'confirmed' | 'ended'
    familiarity?: string; trust?: string; feeling?: string; event?: string; reassessment?: string }[]
}
export interface WorkerRecord extends RoleProfile {
  path?: string; ended?: boolean; runId?: string
  result?: { state: 'completed' | 'failed' | 'aborted'; entryId?: string }
}
export interface GroupHistory {
  id: string
  name: string
  source?: string
  anchorSeq?: number
  messages: import('./desktop-protocol/bot-groups').Message[]
}
export interface AvatarImage { path: string; x: number; y: number; zoom: number }
export interface ChannelManageRequest {
  appId: string
  operation: string
  params?: Record<string, unknown>
  files?: string[]
  output?: string
}

export const channelChatOperations = ['send', 'forward', 'download', 'recall', 'poke', 'react', 'reactions', 'read',
  'history', 'message', 'friends', 'groups', 'members', 'member', 'profile'] as const
export interface ChannelTarget { appId: string; kind: 'user' | 'group'; id: string }
export interface ChannelChatRequest {
  target?: ChannelTarget
  operation: typeof channelChatOperations[number]
  messageId?: string
  messageIds?: string[]
  userId?: string
  text?: string
  face?: number
  mention?: string
  media?: 'record' | 'video' | 'file'
  file?: string
  output?: string
  attachment?: number
  emojiId?: string
  remove?: boolean
  count?: number
}

export const pictureOperations = ['list', 'view', 'save', 'forget', 'send', 'download',
  'stickerSave', 'stickerList', 'stickerDetails', 'stickerView', 'stickerSend', 'stickerDelete', 'stickerPin', 'stickerRename'] as const
export interface ChannelPictureRequest {
  target?: ChannelTarget
  operation?: typeof pictureOperations[number]
  emojiId?: string
  count?: number
  description?: string
  output?: string
  favorites?: boolean
  before?: number
  id?: number
  file?: string
  files?: string[]
  ids?: number[]
  text?: string
  asImage?: boolean
}

export type BotOperation =
  | { action: 'channelRead'; request: import('./desktop-protocol/bot-channels').ChannelReadRequest }
  | { action: 'channelManage'; request: ChannelManageRequest }
  | { action: 'channelChat'; turnId: string; request: ChannelChatRequest }
  | { action: 'replyImage'; turnId: string; request: ChannelPictureRequest }
  | { action: 'channelConnection'; turnId?: string; request: { operation: 'list' } | { operation: 'connect' | 'disconnect'; provider: string; appId: string } }
  | { action: 'blockSender'; turnId: string }
  | { action: 'outreach'; request: import('./desktop-protocol/bot-channels').ChannelOutreachRequest }
  | { action: 'avatar'; image: AvatarImage | null }
  | { action: 'recentGroups'; except?: string }
  | { action: 'group'; turnId?: string; request: import('./desktop-protocol/bot-groups').MemberRequest }
  | { action: 'wakeup'; edit: WakeEdit }
  | { action: 'wake.claim'; id: string }
  | { action: 'thought.changed' }
  | { action: 'workers' }
  | { action: 'worker.save'; session: string; worker: WorkerRecord }
  | { action: 'cognition'; query: string; memoryIds?: string[]; withAccounts?: boolean }
  | { action: 'user.accounts'; accounts: string[] }
  | { action: 'relationship.history'; person: string; offset: number }
  | { action: 'activity'; run: BotRun }
  | { action: 'profile' }
  | { action: 'reflect'; mode?: RecallMode; mood?: string; anchorId?: string }
  | { action: 'people'; update: PeopleUpdate; source: ({ turn: string; existingOnly?: boolean } | { extraction: string; evidenceAt?: number } | { memory: string; revision: number; evidenceAt?: number }) & { peers?: string[]; linkPeers?: string[] } }
  | { action: 'learn'; revision: number; insights: Insight[]; facts: Fact[]; merged: string[][] }
  | { action: 'note'; summary: string; sources: Pick<Fact, 'id' | 'revision'>[] }
  | { action: 'recall'; query: string }
  | { action: 'retain'; entries: BotTurnEntry[] }
  | { action: 'daily' }
  | { action: 'pauseDaily' }
  | { action: 'commit'; changes: MemoryChange[]; evidenceAt?: number; sources?: Pick<Fact, 'id' | 'revision'>[] }
export type BotChannel = (operation: BotOperation, signal?: AbortSignal) => Promise<unknown>
