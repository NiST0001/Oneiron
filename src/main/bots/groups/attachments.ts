import { randomUUID } from 'node:crypto'
import { constants, copyFile, mkdir, readFile, rm, stat } from 'node:fs/promises'
import { basename, join } from 'node:path'
import type { ImageContent } from '@earendil-works/pi-ai'
import { desktopAttachmentMimeType, nativeAttachmentMimeType } from '../../../shared/desktop-protocol/native-attachments'
import { isNativeTextReferencePath } from '../../../shared/desktop-protocol/native-text-references'

import type { GroupAttachment } from '../../../shared/desktop-protocol/bot-groups'
export type { GroupAttachment } from '../../../shared/desktop-protocol/bot-groups'

const folder = (root: string, id: string) => join(root, 'group-attachments', id)

// Keep only metadata in the transcript. Directory selections point at the live project.
export function captureAttachments(root: string, id: string, paths: string[]) {
  return withAttachments(root, id, paths, files => files)
}

export async function withAttachments<T>(root: string, id: string, paths: string[], commit: (files: GroupAttachment[]) => T): Promise<T> {
  const batch = join(folder(root, id), randomUUID())
  const attachments: GroupAttachment[] = []
  try {
    // Finish each copy before advancing so rollback never races pending writes.
    for (const [i, source] of paths.entries()) {
      const name = basename(source) || source
      if ((await stat(source)).isDirectory()) {
        attachments.push({ name, path: source, kind: 'directory' })
        continue
      }
      const directory = join(batch, String(i)), path = join(directory, name)
      await mkdir(directory, { recursive: true })
      await copyFile(source, path, constants.COPYFILE_FICLONE)
      const mimeType = nativeAttachmentMimeType(path)
      if (mimeType) attachments.push({ name, path, kind: 'image', mimeType })
      else attachments.push({ name, path, kind: isNativeTextReferencePath(name) ? 'text' : 'file' })
    }
    return commit(attachments)
  } catch (error) {
    await rm(batch, { recursive: true, force: true })
    throw error
  }
}

export function removeAttachments(root: string, id: string): Promise<void> {
  return rm(folder(root, id), { recursive: true, force: true })
}

// The SDK estimates image tokens per block, without inspecting the original bytes.
export function estimateGroupImages(attachments: GroupAttachment[] = []): ImageContent[] {
  return attachments.filter(a => a.kind === 'image').map(({ mimeType }) => ({ type: 'image', mimeType, data: '' }))
}

export async function groupImages(attachments: GroupAttachment[] = [], mediaFiles: string[] = [], signal?: AbortSignal): Promise<ImageContent[]> {
  const images: ImageContent[] = []
  const paths = attachments.filter(a => a.kind === 'image' || a.kind === 'file').map(a => a.path)
  for (const file of paths.concat(mediaFiles)) {
    const mimeType = desktopAttachmentMimeType(file)
    if (mimeType) images.push({ type: 'image', mimeType, data: await readFile(file, { encoding: 'base64', signal }) })
  }
  return images
}

export async function prepareReferences(attachments: GroupAttachment[], signal?: AbortSignal) {
  let prepared = attachments
  for (const [i, a] of attachments.entries()) {
    if (a.kind !== 'text' || a.reference !== undefined) continue
    if (prepared === attachments) prepared = attachments.slice()
    const content = new TextDecoder().decode(await readFile(a.path, { signal }))
    prepared[i] = { ...a, reference: `[文件参考 @${a.name.replace(/\s+/g, '_')}]\n<reference-content>\n${content}\n</reference-content>` }
  }
  return prepared
}

export function attachmentText(attachments: GroupAttachment[], current: boolean) {
  let image = 0
  const references: string[] = []
  const paths = attachments.map(a => {
    const { kind, path, name } = a
    if (kind === 'directory') return `项目目录：${path}`
    if (kind === 'image') return `图片 ${++image}（${name}）快照：${path}`
    if (current && kind === 'text' && a.reference) references.push(a.reference)
    return `文件（${name}）快照：${path}`
  })
  return [paths.join('\n'), ...references].join('\n\n')
}
