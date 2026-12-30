/** Plan allowlist names only; callers still verify the actual tool source. */
export const PLAN_READ_ONLY_BUILTIN_TOOL_NAMES = ['read', 'grep', 'find', 'ls'] as const

/** Public SDK tool names. */
export const ONEIRON_TOOLS = {
  task: 'oneiron_task',
  askUser: 'oneiron_ask_user',
  subagents: 'oneiron_subagents',
  creation: 'oneiron_creation',
  speech: 'oneiron_speech',
  sessions: 'oneiron_sessions',
  wakeup: 'oneiron_wakeup',
  group: 'oneiron_group',
  channelRead: 'oneiron_channel_read',
  channelConnection: 'oneiron_channel_connection',
  channelManage: 'oneiron_channel_manage',
  channelChat: 'oneiron_channel_chat',
  replyImage: 'oneiron_reply_image',
  blockSender: 'oneiron_block_sender',
  outreach: 'oneiron_outreach',
  avatar: 'oneiron_avatar',
  relationship: 'oneiron_relationship',
  pluginTool: 'oneiron_plugin_tool',
  memorySearch: 'oneiron_cognition_memory_search',
  memoryRequest: 'oneiron_cognition_memory_request'
} as const
export function currentCapabilityId(id: string) {
  if (id === 'tool:oneiron_qq_manage') return `tool:${ONEIRON_TOOLS.channelManage}`
  if (id === 'tool:oneiron_qq_chat') return `tool:${ONEIRON_TOOLS.channelChat}`
  return id === 'tool:oneiron_napcat' ? `tool:${ONEIRON_TOOLS.outreach}` : id
}

export const CHANNEL_TOOLS: ReadonlySet<string> = new Set([
  ONEIRON_TOOLS.outreach, ONEIRON_TOOLS.channelRead, ONEIRON_TOOLS.channelChat, ONEIRON_TOOLS.replyImage, ONEIRON_TOOLS.channelManage
])

export const SUBAGENT_CAPABILITY_ID = `tool:${ONEIRON_TOOLS.subagents}` as const

export const CREATION_TOOL_NAME = ONEIRON_TOOLS.creation
/** A batch edits one project snapshot, without file or provider operations. */
export const CREATION_BATCH_OPERATIONS = [
  'entities.save', 'entities.remove', 'types.save', 'assets.update', 'timeline.edit', 'sequences.save', 'video.edit'
] as const
export const CREATION_LIBRARY_QUERIES = [
  'project.validate', 'assets.metadata', 'assets.graph', 'entities.compare', 'entities.consistency', 'nodes.dependencies',
  'assets.search', 'assets.inspect', 'assets.relations', 'assets.unused', 'text.read', 'text.search', 'text.outline',
  'text.references', 'entities.inspect', 'entities.relations', 'jobs.search', 'project.missing', 'project.dependencies', 'project.history'
] as const
export const CREATION_UI_OPERATIONS = ['ui.selection', 'ui.navigate', 'ui.select', 'ui.locate', 'ui.preview', 'ui.compare',
  'ui.filter', 'ui.search', 'ui.graph', 'ui.play', 'ui.pause', 'ui.seek', 'ui.focus'] as const
export const CREATION_SHARED_OPERATIONS = [
  'generate.preview', 'generate.attach', 'clip.thumbnails', 'entities.tags', 'entities.link', 'assets.delete', 'sequences.remove', 'history.delete',
  'assets.organize', 'assets.batchRename', 'assets.move', 'assets.copy', 'assets.createFolder', 'folders.edit',
  'text.create', 'text.save',
  'home', 'open', 'rename', 'pack', 'assets.import', 'assets.relink', 'assets.duplicates', 'assets.similar', 'assets.compare',
  'transfer', 'nodes.edit', 'nodes.switch', 'nodes.audio',
  'providers', 'providers.models', 'compare', 'render.batch', 'video.prerender', 'captions.transcribe', 'captions.synthesize', 'captions.import', 'captions.export', 'exchange.import', 'exchange.export',
  'proxies.list', 'proxies.build', 'proxies.clear', 'proxies.relink', 'previews.rebuild', 'mix.analyze', 'video.inspect', 'frames.analyze', 'frames.capture',
  ...CREATION_BATCH_OPERATIONS, 'batch', 'undo', 'redo', 'generate.prepare', 'generate.submit', 'generate.status', 'render'
] as const
/** The editor keeps project registration, grants, live playback, recording and grant settings. */
export const CREATION_TOOL_OPERATIONS = [
  ...CREATION_SHARED_OPERATIONS, ...CREATION_LIBRARY_QUERIES, ...CREATION_UI_OPERATIONS,
  'project.collect', 'assets.contactSheet', 'assets.convert', 'assets.extractAudio', 'assets.replace', 'assets.autoTag',
  'entities.merge', 'entities.extract', 'nodes.layout', 'nodes.duplicate', 'nodes.template', 'nodes.run',
  'assets.versions', 'text.replace', 'entities.batch', 'entities.removeFields', 'entities.variants', 'entities.fromAssets'
] as const
