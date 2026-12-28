import type { AgentDomainParameters } from '../../shared/desktop-protocol/agent'
import type { ConnectionOwner } from '../connection-owner'
import type { createNativeConversationService } from '../native/conversation/conversation'
import { NativeJpegPreviewWorker } from '../native/media/jpeg-preview-worker'
import { NativeRemoteResourceService, type NativeRemoteResourcePorts } from '../native/media/remote-resources'

export function createRemoteRequests(owner: ConnectionOwner,
  conversation: Pick<ReturnType<typeof createNativeConversationService>, 'assertSelected'>,
  externalOpener: NativeRemoteResourcePorts['externalOpener'], readOnly: boolean, previewExecutable?: string) {
  const opener = new NativeRemoteResourceService(owner, { externalOpener })
  const previews = new Set<NativeRemoteResourceService>()

  async function request(method: 'resources.preview' | 'resources.open', params: AgentDomainParameters[typeof method]) {
    const selection = conversation.assertSelected(params.target)
    const guard = () => { owner.assertCurrent(); selection() }
    guard()
    // The opener owns its helper independently of image downloads.
    if (method === 'resources.open') {
      const result = await opener.openLink(owner, params, guard)
      guard()
      return { target: result.target, url: result.sourceUrl, opened: result.opened }
    }
    const resource = new NativeRemoteResourceService(owner, readOnly ? {} : {
      jpegEncoder: new NativeJpegPreviewWorker(owner, previewExecutable)
    })
    previews.add(resource)
    try {
      const result = await resource.preview(owner, params, guard)
      guard()
      return { target: result.target, url: result.sourceUrl, thumbnail: result.thumbnail }
    } finally {
      await resource.shutdown()
      previews.delete(resource)
    }
  }

  return {
    request, opener,
    retirePreviews() { for (const resource of previews) resource.retire() },
    closePreviews: () => Array.from(previews, resource => resource.shutdown())
  }
}
