/** Shared service event names used by the Node host and native pipe.
 * Keep the wire literals stable; request methods are defined in desktop-protocol/agent.ts.
 */
export const IPC_EVENTS = {
  SubagentSessions: 'oneiron:subagent-sessions',
  AgentEvent: 'oneiron:agent-event',
  AgentStatus: 'oneiron:agent-status',
  AgentMcpStatus: 'oneiron:agent-mcp-status',
  AgentRunCheckpoint: 'oneiron:agent-run-checkpoint',
  AgentRunTelemetry: 'oneiron:agent-run-telemetry',
  AgentState: 'oneiron:agent-state',
  VerificationRuns: 'oneiron:verification-runs',
  VerificationLog: 'oneiron:verification-log',
  BotGroup: 'oneiron:bot-group',
  BotAvatar: 'oneiron:bot-avatar',
  BotChannels: 'oneiron:bot-channels',
  GitSnapshot: 'oneiron:git-snapshot',
  CreationProjectChanged: 'oneiron:creation-project-changed',
  CreationRenderProgress: 'oneiron:creation-render-progress',
  AgentSessions: 'oneiron:agent-sessions',
  AgentRunningSessions: 'oneiron:agent-running-sessions',
  AgentUnreadSessions: 'oneiron:agent-unread-sessions',
  AgentTree: 'oneiron:agent-tree',
  ToolPermissionRequests: 'oneiron:tool-permission-requests',
  ExtensionUiRequests: 'oneiron:extension-ui-requests',
  ModelProviderAuthState: 'oneiron:model-provider-auth-state',
  TerminalData: 'oneiron:terminal-data'
} as const
