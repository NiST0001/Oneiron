/** Plan allowlist names only; callers still verify the actual tool source. */
export const PLAN_READ_ONLY_BUILTIN_TOOL_NAMES = ['read', 'grep', 'find', 'ls'] as const

/** Public SDK tool names. */
export const ONEIRON_TOOLS = {
  task: 'oneiron_task',
  askUser: 'oneiron_ask_user',
  subagents: 'oneiron_subagents',
  creation: 'oneiron_creation',
  sessions: 'oneiron_sessions',
  wakeup: 'oneiron_wakeup',
  pluginTool: 'oneiron_plugin_tool',
  memorySearch: 'oneiron_cognition_memory_search',
  memoryRequest: 'oneiron_cognition_memory_request'
} as const
export const SUBAGENT_CAPABILITY_ID = `tool:${ONEIRON_TOOLS.subagents}` as const

export const CREATION_TOOL_NAME = ONEIRON_TOOLS.creation
/** A batch edits one project snapshot, without file or provider operations. */
export const CREATION_BATCH_OPERATIONS = [
  'entities.save', 'entities.remove', 'types.save', 'assets.update', 'timeline.edit', 'sequences.save'
] as const
/** The editor keeps project registration, grants, live playback, recording and grant settings. */
export const CREATION_TOOL_OPERATIONS = [
  'home', 'open', 'rename', 'pack', 'assets.import', 'assets.relink', 'transfer', 'nodes.edit', 'nodes.switch', 'nodes.audio',
  'providers', 'providers.models', 'compare', 'captions.import', 'captions.export', 'exchange.import', 'exchange.export',
  'proxies.list', 'proxies.build', 'proxies.clear', 'proxies.relink', 'previews.rebuild', 'mix.analyze', 'frames.analyze', 'frames.capture',
  ...CREATION_BATCH_OPERATIONS, 'batch', 'undo', 'redo', 'generate.prepare', 'generate.submit', 'generate.status', 'render'
] as const
