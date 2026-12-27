import { randomUUID } from 'node:crypto'
import { basename, dirname } from 'node:path'
import type { Asset, OpenProject } from '../../../shared/creation'
import { assetDestination, assetDirectories, diskName, placeAsset } from '../folders'
import { type ItemProgress, mediaBatch } from './common'
import { withCopies, type Copy } from './files'
import { appendEntityCopies } from './entity-media'

interface StageOptions {
  previous?: Asset
  folder?: ReturnType<typeof assetDestination>
  progress?: ItemProgress
  entityKind?: string
  title?: string
  transaction?: Copy
}

export async function stageMedia(open: OpenProject, paths: string[], options: StageOptions): Promise<Asset[]> {
  const { previous, folder, progress, entityKind, title, transaction } = options
  const { describeMedia } = await import('../media')
  const root = dirname(open.entry.file)
  const destination = folder?.id ?? previous?.folderId ?? (previous?.folder ? `folder:${previous.folder}` : undefined)
  const directory = destination && assetDirectories(open.project).get(destination)
  const stage = async (copy: Copy) => {
    const added: Asset[] = []
    for (const file of mediaBatch(paths, progress)) {
      const path = await copy(file, directory, title)
      const media = await describeMedia(root, path)
      if (previous && previous.kind !== media.kind) throw new Error('重连素材须与原素材类型一致')
      if (entityKind === 'audio' && media.kind !== 'audio') throw new Error('请选择音频文件')
      if (entityKind === 'image' && media.kind !== 'image') throw new Error('请选择图片文件')
      if (entityKind === 'video' && media.kind !== 'video') throw new Error('请选择视频文件')
      if ((folder?.id === 'image' || folder?.id === 'output:image') && media.kind !== 'image') throw new Error('图像目录只接收图片')
      if (folder && (folder.id === 'text' || folder.path.startsWith('assets/文本/')) && media.kind !== 'text') throw new Error('文本目录只接收文本文件')
      const asset: Asset = {
        ...media, path, previewKey: randomUUID(), id: previous?.id ?? randomUUID(), name: basename(path),
        tags: previous ? [...previous.tags] : [], folder: previous?.folder ?? '', updatedAt: Date.now()
      }
      if (previous?.folderId) asset.folderId = previous.folderId
      if (previous?.links) asset.links = [...previous.links]
      if (folder) placeAsset(asset, folder)
      added.push(asset)
    }
    return added
  }
  return transaction ? stage(transaction) : withCopies(root, stage)
}

export async function importRendered(open: OpenProject, file: string, folderId: string, title: string, copy?: Copy) {
  const [asset] = await stageMedia(open, [file], {
    folder: assetDestination(open.project, folderId), title: diskName(title.replace(/[/\\]/g, '_')), transaction: copy
  })
  open.project.assets.push(asset)
  return asset
}

export async function importAssets(open: OpenProject, paths: string[], folderId?: string, progress?: ItemProgress, entityKind?: string): Promise<Asset[]> {
  const folder = folderId === undefined ? undefined : assetDestination(open.project, folderId)
  const added = await stageMedia(open, paths, { folder, progress, entityKind })
  open.project.assets.push(...added)
  if (folderId?.startsWith('entity:')) appendEntityCopies(open.project, folderId, added)
  return added
}
