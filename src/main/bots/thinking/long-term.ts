import type { ExecutionAssessment } from '../feedback/deviation'
import type { GoalState } from './goal'

export interface GoalStage {
  title: string
  criterion: string
  strategy?: string
  result?: ExecutionAssessment
}

export interface LongGoal extends GoalState {
  id: string
  intent: string
  priority: number
  stages: GoalStage[]
  index: number
  status: 'active' | 'paused' | 'completed' | 'abandoned'
  reviewSeconds: number
  reviewAt: number
  updatedAt: number
  reason?: string
  assessment?: ExecutionAssessment
}

export interface LongTermState { goals?: LongGoal[] }

export const goalPrompt = [
  '仅在软件内私聊或自主思考中，结合明确的长期需求、持续挂念和已有反馈，按需提议一项 psyche.goal。临时请求用原有方式处理。',
  '新增用 {operation:"create",intent:"跨多次行动的目的与范围",priority:3,stages:[{title:"阶段成果",criterion:"可核对的完成条件",strategy:"可选做法"}],reviewSeconds:86400}。按依赖排列阶段，优先级为整数 1–5（5 最高），复查间隔填正整数秒，编号由程序分配。',
  '已有目标沿用 id，结合当前阶段 stages[index]、实际进展 progress、偏差 assessment 和策略效果调整。用 {operation:"revise",id,reason,priority,reviewSeconds,stages}，只填变化项和原因，stages 从当前阶段起完整替换剩余阶段，保留已完成成果。',
  '条件暂缺用 {operation:"pause",id,reason}，恢复用 {operation:"resume",id,reason,reviewSeconds}，需求消失用 {operation:"abandon",id,reason}。仅凭实际唤醒回执验收，省略完成声明。复查沿自主活动授权及现有排期，避免重复安排。'
].join(' ')
