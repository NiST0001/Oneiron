import { randomUUID } from 'node:crypto'
import type { CreationCommand } from '../../../shared/creation'
import type { CreationProjectChange } from '../../../shared/desktop-protocol/agent'

type Target = Pick<CreationProjectChange, 'projectId' | 'revision'>
type WindowRequest = Target & { ui: Target & { op: string } }

export function createCreationUi(publisher: () => ((change: CreationProjectChange) => void) | undefined) {
  const pending = new Map<string, Target & { resolve(value: unknown): void }>()

  function request({ projectId, revision, ui }: WindowRequest) {
    const publish = publisher()
    if (!publish) return { error: '创作窗口不可用' }
    const requestId = randomUUID()
    return new Promise(resolve => {
      pending.set(requestId, { projectId, revision, resolve })
      try { publish({ projectId, revision, ui: { ...ui, requestId } }) }
      catch { resolve({ error: '创作窗口不可用' }) }
    }).finally(() => pending.delete(requestId))
  }

  function replyLane(lane: string, { requestId }: CreationCommand['args']) {
    return typeof requestId === 'string' && pending.has(requestId) ? `${lane}:${requestId}` : lane
  }

  function reply({ requestId, projectId, revision, report, error }: CreationCommand['args']) {
    if (typeof requestId !== 'string') return { acknowledged: false }
    const target = pending.get(requestId)
    if (!target || target.projectId !== projectId || target.revision !== revision) return { acknowledged: false }
    pending.delete(requestId)
    target.resolve(typeof error === 'string' ? { error } : { projectId, revision, report })
    return { acknowledged: true }
  }

  function windowClosed() {
    for (const target of pending.values()) target.resolve({ error: '创作窗口已关闭' })
    pending.clear()
  }

  return { request, replyLane, reply, windowClosed }
}
