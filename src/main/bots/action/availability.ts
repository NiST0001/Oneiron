import type { SubagentTask } from '../../agent/subagents'
import { ONEIRON_TOOLS as tools, CHANNEL_TOOLS } from '../../../shared/capabilities'

const memberTools = new Set<string>([
  ...CHANNEL_TOOLS, tools.channelConnection, tools.relationship, tools.group, tools.avatar,
  tools.wakeup, tools.memorySearch, tools.memoryRequest
])

type ToolScene = Pick<SubagentTask, 'botStage' | 'botGroup' | 'botWakeup' | 'workerSession' | 'workerPlugins'>

/** Select from the parent's tools; the runner owns SDK source checks and live permissions. */
export function botToolAvailability({ botStage: stage, botGroup: group, botWakeup: wakeup, workerSession, workerPlugins }: ToolScene) {
  const guest = !!group?.externalChannel && !group.owner
  const useBoundary = !!workerSession && !stage && !guest
  function allows(name: string, builtin: boolean, boundaryTool: boolean) {
    if (stage) return stage.memorySearch && name === tools.memorySearch
    if (guest) return !!workerSession && (name === tools.relationship || (!!group.messaging && (group.replyImage
      ? CHANNEL_TOOLS.has(name) : name === tools.channelRead || name === tools.outreach)))
    if (builtin) return true
    if (!workerSession) return false
    if (group?.messaging && name === tools.blockSender) return true
    if (wakeup && name === tools.sessions) return true
    if ((group || wakeup) && memberTools.has(name)) return true
    if (name === tools.pluginTool) return !!workerPlugins
    return name === tools.creation || name === tools.speech || boundaryTool
  }
  return { guest, useBoundary, allows }
}
