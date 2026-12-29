import { mindOf, type Bot } from '../../../shared/bots'

export function memoryPolicy({ settings, embedding }: Pick<Bot, 'settings' | 'embedding'>) {
  const cognitive = settings.mode === 'cognition'
  const enabled = !cognitive || mindOf(settings).memory
  const available = enabled && !!embedding
  const automatic = available && (cognitive ? settings.autoMemory !== false : !!settings.memoryProfile.model)
  // Older profiles used the automatic switch to choose between the two triggers.
  const modelMemory = settings.modelMemory ?? (settings.autoMemory === false)
  return { enabled, available, automatic, modelMemory, canRequest: cognitive && available && modelMemory }
}
