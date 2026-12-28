import type { GroupRunner } from '../../bots/groups'
import type { GroupReporter } from '../../bots/groups/runtime'
import type { BridgeRuntime } from './runtime'

type BotReflectionPort = Pick<BridgeRuntime,
  | 'assertHistoryAvailable' | 'backendKeysBySessionPath' | 'backendPool' | 'backendStillOwned'
  | 'policyPipes' | 'startBackend'
>

export function reflectBot(bridge: BotReflectionPort, cwd: string, sessionPath: string) {
  return backgroundCommand(bridge, cwd, sessionPath, 'bot-reflect', '')
}

export function wakeBot(bridge: BotReflectionPort, cwd: string, sessionPath: string, id: string, signal: AbortSignal) {
  return backgroundCommand(bridge, cwd, sessionPath, 'bot-wakeup', id, { id, signal })
}

export async function groupBot(bridge: BotReflectionPort, ...[bot, turn, signal, progress, groupYolo]: Parameters<GroupRunner>) {
  const raw = await backgroundCommand(bridge, bot.cwd, bot.sessionPath!, 'bot-group', JSON.stringify(turn), { id: turn.id, signal, progress, groupYolo, wait: bot.settings.mode === 'cognition' || turn.externalChannel || !!turn.delivery })
  if (raw === 'busy') throw new Error('智能体正在处理其他会话')
  return JSON.parse(raw) as Awaited<ReturnType<GroupRunner>>
}

async function backgroundCommand(bridge: BotReflectionPort, cwd: string, sessionPath: string,
  name: 'bot-reflect' | 'bot-wakeup' | 'bot-group', argument: string,
  turn?: { id: string; wait?: boolean; signal: AbortSignal; progress?: GroupReporter; groupYolo?: () => boolean }): Promise<string> {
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
  if (!turn?.wait && name !== 'bot-reflect' && (state.isStreaming || state.isCompacting || state.pendingMessageCount)) return 'busy'
  const target = { sessionId: state.sessionId, sessionPath, leafId: null }
  turn?.signal.throwIfAborted()
  const stop = () => { void pipe.runDesktop({ ...target, name: name === 'bot-wakeup' ? 'bot-wakeup-stop' : 'bot-group-stop', argument: turn!.id }).catch(() => {}) }
  turn?.signal.addEventListener('abort', stop)
  try {
    const request = { name, argument, ...target }
    return await pipe.runDesktop(request, turn?.progress && (event => {
      if (!turn.signal.aborted && bridge.backendStillOwned(backend)) turn.progress?.(event)
    }), turn?.groupYolo)
  } finally { turn?.signal.removeEventListener('abort', stop) }
}
