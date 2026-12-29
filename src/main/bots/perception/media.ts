import { dirname } from 'node:path'
import { routeMedia } from '../../multimodal/input'
import type { RoomContext } from './windows'

type MediaArgs = Parameters<typeof routeMedia>
interface GroupMedia {
  model: () => MediaArgs[2]
  registry: () => MediaArgs[3]
  appendUsage: MediaArgs[5]
  decisionVision?: () => boolean
}

export async function routeGroupMedia(context: RoomContext, signal: AbortSignal, deps: GroupMedia) {
  const speech = process.env.ONEIRON_SPEECH_SETTINGS_FILE
  if (!context.images.length || !speech) return
  const reading = context.room.reading
  const media = await routeMedia(dirname(speech), { text: reading ? '' : context.user.text, images: context.images },
    deps.model(), deps.registry(), signal, record => deps.appendUsage(record), deps.decisionVision?.())
  if (reading) reading.mediaNotes = media.text || undefined
  else context.user.text = context.recent[context.currentIndex]!.text = media.text
  const sources = context.room.imageSources!
  context.room.imageSources = media.imageSources.length ? media.imageSources.map(index => sources[index]!) : undefined
  context.room.nativeSources = media.nativeSources.length ? media.nativeSources.map(index => sources[index]!) : undefined
  context.images = media.images
  context.pictures = media.pictures
  return media.native
}
