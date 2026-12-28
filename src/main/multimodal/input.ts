import type { Api, ImageContent, Model } from '@earendil-works/pi-ai'
import type { ExtensionAPI, ExtensionContext } from '@earendil-works/pi-coding-agent'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DESKTOP_ATTACHMENT_TYPES } from '../../shared/desktop-protocol/native-attachments'
import { convertMedia } from './convert'
import { readMultimodal, type MultimodalSettings } from './settings'

type Identity = { provider?: string; modelId?: string }
type Media = { text: string; images: ImageContent[] }
type Chat = Model<Api>
const formats = new Set(['application/pdf', 'video/mp4', 'video/webm', 'video/quicktime', 'video/x-msvideo',
  'audio/mpeg', 'audio/wav', 'audio/aac', 'audio/ogg', 'audio/flac'])

function google({ provider, modelId }: Identity) {
  return (provider === 'google' || provider === 'google-vertex') &&
    /^gemini-(?:2\.5|3(?:\.\d+)?)-(?:flash|pro)(?:-lite)?(?:-preview)?$/.test(modelId ?? '')
}

export function nativeParts(model: Chat) {
  return google({ provider: model.provider, modelId: model.id }) && model.input.includes('image') &&
    (model.provider === 'google' ? model.api === 'google-generative-ai' : model.api === 'google-vertex')
}

async function convert(profile: string, input: Media, config: MultimodalSettings, native: boolean, vision: boolean, signal: AbortSignal) {
  const notes = [input.text], images: ImageContent[] = []
  const imageSources: number[] = [], nativeSources: number[] = []
  for (const [index, part] of input.images.entries()) {
    signal.throwIfAborted()
    const mime = part.mimeType
    const gif = mime === 'image/gif'
    if ((mime.startsWith('image/') && (!gif || !config.autoConvert)) ||
        ((config.preferNative || !config.autoConvert) && native && formats.has(mime))) {
      images.push(part)
      if (mime.startsWith('image/')) imageSources.push(index)
      else nativeSources.push(index)
      continue
    }
    if (!config.autoConvert) throw new Error('当前模型缺少此附件的原生接口，请开启自动转换')
    const kind = gif ? 'gif' : mime === 'application/pdf' ? 'pdf' : mime.startsWith('audio/') ? 'audio' : 'video'
    const ext = Object.entries(DESKTOP_ATTACHMENT_TYPES).find(([, value]) => value === mime)?.[0]
    const dir = await mkdtemp(join(tmpdir(), 'oneiron-input-'))
    try {
      const file = join(dir, 'input.' + ext)
      await writeFile(file, Buffer.from(part.data, 'base64'))
      const result = await convertMedia(file, kind, { ...config, profile, vision, signal })
      if (!result.text && !result.images.length) throw new Error('未取得有效媒体内容')
      const frames = result.images.length ? '画面 ' + (imageSources.length + 1) + '–' + (imageSources.length + result.images.length) : ''
      notes.push(['[附件 ' + (index + 1) + ' · ' + mime + '] ' + frames, result.text].filter(Boolean).join('\n'))
      images.push(...result.images)
      for (const _ of result.images) imageSources.push(index)
    } finally { await rm(dir, { recursive: true, force: true }) }
  }
  return { text: notes.filter(Boolean).join('\n\n'), images, imageSources, nativeSources }
}

// Convert locally before dispatch where possible. Google originals stay on the
// private lane until the actual runtime model and API are known.
export async function prepareDesktopMedia(profile: string, text: string, images: ImageContent[], target: Identity = {}) {
  if (images.every(i => i.mimeType.startsWith('image/') && i.mimeType !== 'image/gif')) return { text, images }
  const result = await convert(profile, { text, images }, await readMultimodal(profile), google(target), true, new AbortController().signal)
  return { text: result.text, images: result.images }
}

export async function routeMedia(profile: string, input: Media, model: Chat, registry: ExtensionContext['modelRegistry'],
  signal: AbortSignal, meter: ExtensionAPI['appendUsage'], decisionVision = false) {
  const config = await readMultimodal(profile)
  const vision = model.input.includes('image')
  const describe = config.autoConvert && config.model && (!config.preferNative || !vision)
  const converted = await convert(profile, input, config, nativeParts(model), vision || !!describe || decisionVision, signal)
  const images = converted.images.filter(i => i.mimeType.startsWith('image/'))
  const native = converted.images.filter(i => !i.mimeType.startsWith('image/'))
  const { imageSources, nativeSources } = converted
  const parts = { native, imageSources, nativeSources, pictures: decisionVision && images.length ? images : undefined }
  if (!images.length || (!describe && vision)) return { text: converted.text, images, ...parts }
  if (!describe && parts.pictures) return { text: [converted.text, '本轮有 ' + images.length + ' 张图片，由思考直接查看。'].filter(Boolean).join('\n'), images: [], ...parts }
  if (!describe) throw new Error('当前模型仅支持文字，请在多模态输入中配置视觉理解模型并开启自动转换')
  const helper = registry.find(config.provider, config.model)
  if (!helper?.input.includes('image')) throw new Error('指定的视觉理解模型不可用或缺少图片输入能力')
  signal.throwIfAborted()
  const result = await registry.streamSimple(helper, {
    systemPrompt: '依次描述所给图片或连续画面。保留可辨文字、人物动作和变化，仅报告观察结果。',
    messages: [{ role: 'user', content: [{ type: 'text', text: '请按顺序描述画面。' }, ...images], timestamp: Date.now() }]
  }, { signal, maxRetries: 0 }).result()
  meter({ kind: 'media_understanding', provider: result.provider, model: result.model, usage: result.usage })
  signal.throwIfAborted()
  const description = result.content.flatMap(c => c.type === 'text' ? [c.text] : []).join('\n').trim()
  if (result.stopReason !== 'stop' || !description) throw new Error('视觉理解模型未返回完整描述')
  return { text: [converted.text, '[媒体描述]\n' + description].filter(Boolean).join('\n\n'), images: [], ...parts }
}
