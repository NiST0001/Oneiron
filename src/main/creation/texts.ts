import { createHash, randomUUID } from 'node:crypto'
import { mkdir, readFile, readdir, realpath, rename, unlink, writeFile } from 'node:fs/promises'
import { basename, dirname, extname, join } from 'node:path'
import { TextDecoder } from 'node:util'
import type { Asset, OpenProject } from '../../shared/creation'
import { availableName, assetRoot } from './assets'
import { assetDestination, assetDirectories, diskKey, placeAsset } from './folders'
import { stamp, type DiskIndex } from './disk-identity'
import { textExtension, textFormat } from './text-format'

export interface TextWrite {
  id: string
  path: string
  before: string | null
  after: string | null
}

export interface TextDocument {
  assetId: string
  name: string
  path: string
  format: string
  content: string
  hash: string
  bytes: number
  lineEnding: 'lf' | 'crlf'
  bom: boolean
}

export interface TextSaved {
  assetId: string
  hash: string
  bytes: number
  lineEnding: 'lf' | 'crlf'
  bom: boolean
}

const hash = (bytes: Buffer) => createHash('sha256').update(bytes).digest('hex')

function decode(data: Buffer, path: string): { raw: string; text: string; bom: boolean } {
  const bom = data.length >= 3 && data[0] === 0xef && data[1] === 0xbb && data[2] === 0xbf
  const body = bom ? data.subarray(3) : data
  let text: string
  try { text = new TextDecoder('utf-8', { fatal: true }).decode(body) }
  catch { throw new Error(`文本须为 UTF-8 编码：${basename(path)}`) }
  return { raw: (bom ? '\uFEFF' : '') + text, text, bom }
}

async function readAsset(open: OpenProject, asset: Asset): Promise<{ data: Buffer; decoded: ReturnType<typeof decode> }> {
  const root = await assetRoot(open.entry, [asset.path])
  const data = await readFile(join(root, asset.path))
  return { data, decoded: decode(data, asset.path) }
}

export async function readTextAsset(open: OpenProject, assetId: string): Promise<TextDocument> {
  const asset = open.project.assets.find(item => item.id === assetId)
  if (!asset || asset.kind !== 'text') throw new Error('请选择文本文件')
  const format = textFormat(asset.path) ?? asset.textFormat
  if (!format) throw new Error('不支持的文本格式')
  const { data, decoded } = await readAsset(open, asset)
  const lineEnding = decoded.text.includes('\r\n') ? 'crlf' : 'lf'
  return {
    assetId: asset.id, name: asset.name, path: asset.path, format, content: decoded.text.replace(/\r\n?/g, '\n'),
    hash: hash(data), bytes: data.length, lineEnding, bom: decoded.bom
  }
}

export async function applyTextEdit(open: OpenProject, op: string, args: Record<string, unknown>, writes: TextWrite[]): Promise<TextSaved> {
  const { project } = open
  if (op === 'text.create') {
    let name = String(args.name ?? '').trim()
    if (!name || name === '.' || name === '..' || /[\\/\0]/.test(name)) throw new Error('请填写文本名称，不含目录')
    if (!extname(name)) {
      const requested = String(args.format ?? 'md').replace(/^\./, '').toLowerCase()
      const extension = textFormat(`x.${requested}`) ? requested : textExtension(requested)
      if (!extension) throw new Error('请选择支持的文本格式')
      name += `.${extension}`
    }
    const format = textFormat(name)
    if (!format) throw new Error('请使用支持的文本扩展名')
    const folder = assetDestination(project, typeof args.folderId === 'string' ? args.folderId : 'text')
    const directory = assetDirectories(project).get(folder.id) ?? folder.path
    const root = dirname(open.entry.file)
    const used = new Set<string>()
    for (const item of project.assets) if (dirname(item.path) === directory) used.add(diskKey(basename(item.path)))
    try { for (const entry of await readdir(join(root, directory))) used.add(diskKey(entry)) } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
    }
    const path = `${directory}/${availableName(name, used)}`
    const asset: Asset = { id: randomUUID(), name: basename(path), kind: 'text', path, tags: [], folder: '',
      updatedAt: Date.now(), textFormat: format }
    placeAsset(asset, folder)
    project.assets.push(asset)
    const content = typeof args.content === 'string' ? args.content.replace(/\r\n?/g, '\n') : ''
    const bytes = Buffer.from(content, 'utf8')
    writes.push({ id: asset.id, path, before: null, after: content })
    return { assetId: asset.id, hash: hash(bytes), bytes: bytes.length, lineEnding: 'lf', bom: false }
  }
  if (op !== 'text.save') throw new Error(`未知文本操作：${op}`)
  const asset = project.assets.find(item => item.id === args.assetId)
  if (!asset || asset.kind !== 'text') throw new Error('请选择文本文件')
  if (typeof args.content !== 'string') throw new Error('请提供文本内容')
  const source = args.content
  const format = textFormat(asset.path) ?? asset.textFormat
  if (!format) throw new Error('不支持的文本格式')
  const { data, decoded } = await readAsset(open, asset)
  if (typeof args.base !== 'string' || args.base !== hash(data)) {
    throw new Error('文本已在磁盘上变更，请重新读取后再保存')
  }
  const lineEnding = decoded.text.includes('\r\n') ? '\r\n' : '\n'
  const content = source.replace(/\r\n?/g, '\n')
  const before = decoded.raw
  const after = (decoded.bom ? '\uFEFF' : '') + (lineEnding === '\r\n' ? content.replace(/\n/g, '\r\n') : content)
  asset.updatedAt = Date.now()
  asset.textFormat = format
  writes.push({ id: asset.id, path: asset.path, before, after })
  const bytes = Buffer.from(after, 'utf8')
  return {
    assetId: asset.id, hash: hash(bytes), bytes: bytes.length,
    lineEnding: lineEnding === '\r\n' ? 'crlf' : 'lf', bom: decoded.bom
  }
}

// Write text files as part of the same publication as the project document.
// A failed publish restores the previous bytes; undo/redo reuses the same path.
export async function withTextWrites(entry: OpenProject['entry'], writes: TextWrite[], written: DiskIndex | undefined, publish: () => Promise<void>) {
  if (!writes.length) return publish()
  const root = await realpath(dirname(entry.file))
  for (const write of writes) {
    if (!write.path.startsWith('assets/') || write.path.split('/').some(part => !part || part === '.' || part === '..' || part.includes('\\'))) {
      throw new Error('请选择工程 assets 目录内的素材文件')
    }
  }
  const target = (path: string) => join(root, path)
  async function put(path: string, bytes: Buffer | string | null) {
    const file = target(path)
    if (bytes === null) {
      await unlink(file).catch(error => { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error })
      return
    }
    const directory = dirname(file)
    await mkdir(directory, { recursive: true })
    if (await realpath(directory) !== directory) throw new Error('请选择工程 assets 目录内的素材文件')
    const temp = `${file}.oneiron-text-${randomUUID()}.tmp`
    try {
      await writeFile(temp, bytes)
      // Capture our own bytes before publication so a later external edit stays visible.
      const info = await stamp(temp)
      await rename(temp, file)
      if (written && info) written[path] = info
    } catch (error) {
      await unlink(temp).catch(() => {})
      throw error
    }
  }
  const previous: { path: string; bytes: Buffer | null }[] = []
  const applied: string[] = []
  try {
    for (const write of writes) {
      const file = target(write.path)
      let existing: Buffer | null = null
      try { existing = await readFile(file) } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error
      }
      previous.push({ path: write.path, bytes: existing })
      await put(write.path, write.after)
      applied.push(write.path)
    }
    await publish()
  } catch (error) {
    for (const path of applied.reverse()) {
      const prior = previous.find(item => item.path === path)
      if (!prior) continue
      await put(prior.path, prior.bytes).catch(() => {})
    }
    throw error
  }
}
