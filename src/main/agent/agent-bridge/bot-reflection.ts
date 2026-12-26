import type { BridgeRuntime } from './runtime'

type BotReflectionPort = Pick<BridgeRuntime,
  | 'assertHistoryAvailable' | 'backendKeysBySessionPath' | 'backendPool' | 'backendStillOwned'
  | 'policyPipes' | 'startBackend'
>

export function reflectBot(bridge: BotReflectionPort, cwd: string, sessionPath: string) {
  return backgroundCommand(bridge, cwd, sessionPath, 'bot-reflect', '')
}

export function wakeBot(bridge: BotReflectionPort, cwd: string, sessionPath: string, id: string) {
  return backgroundCommand(bridge, cwd, sessionPath, 'bot-wakeup', id)
}

export async function groupBot(bridge: BotReflectionPort, ...[bot, turn, signal]: Parameters<import('../../bots/groups').GroupRunner>) {
  const raw = await backgroundCommand(bridge, bot.cwd, bot.sessionPath!, 'bot-group', JSON.stringify(turn), { id: turn.id, signal })
  if (raw === 'busy') throw new Error('智能体正在处理其他会话')
  const result = JSON.parse(raw) as { text: string; error?: string; warning?: string }
  if (result.error) throw new Error(result.error)
  return result
}

async function backgroundCommand(bridge: BotReflectionPort, cwd: string, sessionPath: string,
  name: 'bot-reflect' | 'bot-wakeup' | 'bot-group', argument: string, turn?: { id: string; signal: AbortSignal }): Promise<string> {
  bridge.assertHistoryAvailable()
  const key = bridge.backendKeysBySessionPath.get(sessionPath) ?? sessionPath
  let backend = bridge.backendPool.get(key)
  if (backend) await backend.startPromise
  else backend = await bridge.startBackend(key, cwd, sessionPath)
  if (!bridge.backendStillOwned(backend) || backend.phase !== 'running' || backend.sessionPath !== sessionPath) {
    throw new Error('智能体会话不可用')
  }
  const pipe = bridge.policyPipes.get(backend.client)
  if (!pipe) throw new Error('智能体会话通道不可用')
  const state = await backend.client.getState()
  if (!bridge.backendStillOwned(backend) || backend.phase !== 'running' || !state.sessionId
    || state.sessionFile !== sessionPath) throw new Error('智能体会话尚未就绪')
  if (name !== 'bot-reflect' && (state.isStreaming || state.isCompacting || state.pendingMessageCount)) return 'busy'
  const target = { sessionId: state.sessionId, sessionPath, leafId: null }
  turn?.signal.throwIfAborted()
  const stop = () => { void pipe.runDesktop({ ...target, name: 'bot-group-stop', argument: turn!.id }).catch(() => {}) }
  turn?.signal.addEventListener('abort', stop)
  try { return await pipe.runDesktop({ name, argument, ...target }) }
  finally { turn?.signal.removeEventListener('abort', stop) }
}
