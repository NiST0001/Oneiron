// GPUI agent_wire.rs includes this same whitespace-separated template literal.
export const BOT_OPERATIONS: readonly string[] = `
  group.read group.save group.mode group.yolo group.send group.stop group.delete group.retry group.relations group.seen
  list banks local plugins projects read create save copy archive delete open status mind.edit
  channel.list channel.bind channel.connection channel.unbind channel.groupState channel.settings channel.block channel.alias channel.retry channel.export channel.clear
  memory detail remember update forget
`.trim().split(/\s+/)
