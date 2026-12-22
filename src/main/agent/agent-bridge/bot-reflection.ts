import type { BridgeRuntime } from './runtime'

type BotReflectionPort = Pick<BridgeRuntime,
  | 'assertHistoryAvailable' | 'backendKeysBySessionPath' | 'backendPool' | 'backendStillOwned'
  | 'policyPipes' | 'startBackend'
>

/** Wake the permanent Bot runtime in the background and run one reflection. */
export async function reflectBot(bridge: BotReflectionPort, cwd: string, sessionPath: string): Promise<string> {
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
  return pipe.runDesktop({ name: 'bot-reflect', argument: '', sessionId: state.sessionId, sessionPath, leafId: null })
}
