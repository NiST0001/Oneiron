import type { NativeAttachmentMimeType } from './native-attachments'

export type GroupMode = 'free' | 'host' | 'mention'
export interface GroupMember { botId: string; name: string; duty: string }
export interface Group {
  id: string; name: string; announcement: string; mode: GroupMode; host: string; members: GroupMember[]
  parallel?: number; rounds?: number; budget?: number
}
export type GroupAttachment = { name: string; path: string } & (
  { kind: 'image'; mimeType: NativeAttachmentMimeType } | { kind: 'text'; reference?: string } | { kind: 'file' | 'directory' }
)
export type MemberRequest =
  | { operation: 'list' }
  | { operation: 'read'; groupId: string; before?: number; after?: number }
  | { operation: 'send'; groupId: string; text?: string; images?: string[]; quote?: number }

export interface Message {
  memberPost?: boolean
  seq: number; botId: string | null; name: string; text: string; time: number; notice: number
  attachments?: GroupAttachment[]; quote?: Pick<Message, 'seq' | 'name' | 'text'>
  retry?: { invited?: boolean; phase: GroupTurn['phase']; userSeq: number; through?: number }; round?: number; cwd?: string
}
export interface GroupTurn {
  invited?: boolean
  externalChannel?: boolean
  optionalReply?: boolean
  channelRoom?: { provider: string; appId: string; room: string }
  channelProvider?: string
  channelAppId?: string
  channelOwner?: boolean
  mediaFiles?: string[]
  expires?: number
  id: string; group: Group; member: GroupMember; messages: Message[]; round?: number
  phase: 'direct' | 'discuss' | 'assign' | 'work' | 'summary'
}
export interface GroupProgress { text?: string; thinking?: string; tool?: string; stage?: string }
export interface Speaker extends GroupProgress { botId: string; cwd?: string; sessionPath?: string }
export interface GroupActivity { id: string; revision: number; last: number; unread: number; running: boolean; speaking?: string[] }
export interface GroupSnapshot {
  id: string; revision: number; speakers: readonly Speaker[]; runningMode?: GroupMode; problem?: string; queued?: { count: number; next: string }
}
export type GroupEvent = { id: string; revision: number; activity: GroupActivity } & (
  GroupSnapshot | { base: number; deltas: readonly Speaker[] }
)
export type GroupForm = Omit<Group, 'id' | 'budget'> & { id?: string; budget?: number | string; avatarPng?: number[] | null }
export interface GroupUsagePage { view: 'members' | 'rounds'; page: number }
export interface GroupQuery {
  groupId: string; after?: number; before?: number; background?: boolean; details?: boolean; usagePage?: GroupUsagePage
}
export type GroupRequest =
  | { operation: 'group.save'; args: { group: GroupForm } }
  | { operation: 'group.yolo'; args: GroupQuery & { enabled: boolean; confirmed: true } }
  | { operation: 'group.mode'; args: GroupQuery & { mode: GroupMode } }
  | { operation: 'group.send'; args: GroupQuery & { text: string; paths?: string[]; quote?: number; queue?: boolean } }
  | { operation: 'group.retry'; args: GroupQuery & { seq: number } }
  | { operation: 'group.seen'; args: GroupQuery & { after: number } }
  | { operation: 'group.read' | 'group.stop' | 'group.relations' | 'group.delete'; args: GroupQuery }
