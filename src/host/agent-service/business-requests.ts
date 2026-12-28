import type { NativeBusinessRequest } from '../../shared/desktop-protocol/native-business'
import { NATIVE_DIAGNOSTICS_OPERATION, type NativeCommandDiagnostics } from '../../shared/desktop-protocol/native-command-diagnostics'
import { sameTarget, type NativeConversationTarget } from '../../shared/desktop-protocol/native-conversation'
import type { ConnectionOwner } from '../connection-owner'
import { NativeBusinessPublicationRetiredError, type createNativeBusinessService } from '../native/business/registry'
import { publishNativeSessionEffectResponse, SESSION_EFFECT_OPERATIONS, type createNativeP4SessionEffects } from '../native/business/session-effects'
import type { NativeP4SessionSelectionReceipt } from '../native/business/session-source'
import type { NativeBusinessContext } from '../native/business/types'
import type { createNativeConversationService } from '../native/conversation/conversation'
import { needsTextDownload, type NativeTextTransport } from '../native/conversation/text-transport'

interface Ports {
  owner: ConnectionOwner
  readOnly: boolean
  documentClosed(): boolean
  currentSelection(): NativeP4SessionSelectionReceipt | null
  diagnostics(target: NativeConversationTarget): NativeCommandDiagnostics
  assertBusinessTarget(target: NativeConversationTarget, domain?: string): () => void
  conversation: Pick<ReturnType<typeof createNativeConversationService>, 'assertSelected'>
  effects: ReturnType<typeof createNativeP4SessionEffects>
  sessionEffectContexts: Map<string, NativeBusinessContext>
  textTransport: NativeTextTransport
  business: Pick<ReturnType<typeof createNativeBusinessService>, 'requestParsed'>
}

export function createBusinessRequests({ owner, readOnly, documentClosed, currentSelection, diagnostics,
  assertBusinessTarget, conversation, effects, sessionEffectContexts, textTransport, business }: Ports) {
  let diagnosticsHighWater = 0
  let effectHighWater = 0
  let effectPending = false

  function commandDiagnostics(envelope: NativeBusinessRequest) {
    const { target, intentRevision, args, domain, operation } = envelope
    const receipt = currentSelection()
    if (readOnly || documentClosed() || !target || !receipt
      || !args || typeof args !== 'object' || Array.isArray(args) || Object.keys(args).length
      || intentRevision <= diagnosticsHighWater) throw new Error('Command diagnostics unavailable')
    const check = assertBusinessTarget(target)
    receipt.assertCurrent()
    check()
    diagnosticsHighWater = intentRevision
    // A synchronous private read independent of mutation lanes, with
    // no await between runtime read and reply.
    const payload = diagnostics(target)
    if (documentClosed() || currentSelection() !== receipt) throw new Error('Command diagnostics retired')
    receipt.assertCurrent()
    check()
    return { domain, operation, target, intentRevision, payload }
  }

  function sessionEffect(envelope: NativeBusinessRequest) {
    if (effectPending || envelope.intentRevision <= effectHighWater) throw new Error('Session effect request pending or retired')
    const args = effects.parse(envelope.operation, envelope.args)
    const retained = sessionEffectContexts.get(args.effectId)
    if (!retained) throw new Error('Original session effect operation receipt required')
    let context = retained
    if (envelope.operation === 'effect.take') {
      if (!retained.target || !sameTarget(envelope.target, retained.target)) throw new Error('Session effect original target mismatch')
      retained.assertCurrent()
    } else {
      if (!envelope.target) throw new Error('Session effect acknowledgement target required')
      const guard = conversation.assertSelected(envelope.target)
      context = { target: envelope.target, ownerId: 1, intentRevision: envelope.intentRevision,
        assertCurrent: () => { owner.assertCurrent(); guard() } }
    }
    effectHighWater = envelope.intentRevision; effectPending = true
    try {
      // Keep the original mutation high-water intact through take. Adopt
      // intentionally retires it; publication uses the new selection.
      const result = effects.executeParsed(envelope.operation, args, context)
      owner.assertCurrent()
      const value = publishNativeSessionEffectResponse({ ...envelope, domain: 'sessions' }, result)
      if (envelope.operation === 'effect.ack') sessionEffectContexts.delete(args.effectId)
      const payload = value.payload as Record<string, unknown>
      if (envelope.operation === 'effect.take' && typeof payload.text === 'string' && needsTextDownload(value, payload.text)) {
        return { ...value, payload: { ...payload, text: textTransport.download({ target: payload.target }, payload.text) } }
      }
      return value
    } finally { effectPending = false }
  }

  return function request(envelope: NativeBusinessRequest) {
    if (envelope.domain === 'commands' && envelope.operation === NATIVE_DIAGNOSTICS_OPERATION) return commandDiagnostics(envelope)
    if (envelope.domain === 'sessions' && (SESSION_EFFECT_OPERATIONS as readonly string[]).includes(envelope.operation)) return sessionEffect(envelope)
    const assertModelSelection = envelope.domain === 'models' && envelope.target
      ? assertBusinessTarget(envelope.target, 'models') : undefined
    return business.requestParsed(envelope).then(value => {
      owner.assertCurrent()
      try { assertModelSelection?.() } catch { throw new NativeBusinessPublicationRetiredError() }
      return value
    })
  }
}
