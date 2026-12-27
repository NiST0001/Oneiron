import { createHash } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { basename } from 'node:path'
import type { Outgoing } from './adapter'

interface Prepared {
  upload_id: string
  block_size: string
  parts: { index: number; presigned_url: string }[]
}

const digest = (bytes: Buffer, algorithm = 'md5') => createHash(algorithm).update(bytes).digest('hex')

// Tencent's direct JSON upload accepts up to 5 MB; larger files use signed PUTs.
export async function uploadGroupMedia(file: string, kind: NonNullable<Outgoing['kind']>,
  post: (action: string, data: object) => Promise<unknown>, signal: AbortSignal, active: () => boolean) {
  const bytes = await readFile(file, { signal })
  const base = { file_type: { image: 1, video: 2, record: 3 }[kind], file_name: basename(file) }
  const body = { ...base, srv_send_msg: false }
  let result: unknown
  if (bytes.length <= 5_000_000) {
    result = await post('files', { ...body, file_data: bytes.toString('base64') })
  } else {
    const { upload_id, block_size, parts } = await post('upload_prepare', {
      ...base, file_size: String(bytes.length), md5: digest(bytes), sha1: digest(bytes, 'sha1'),
      md5_10m: digest(bytes.subarray(0, 10002432))
    }) as Prepared
    for (const { index, presigned_url } of parts) {
      if (!active()) throw new Error('已取消群消息发送')
      const block = bytes.subarray(index * Number(block_size), (index + 1) * Number(block_size))
      const response = await fetch(presigned_url, { method: 'PUT', body: block, signal })
      await response.body?.cancel()
      if (!response.ok) throw new Error('QQ 分片上传失败：' + response.status)
      await post('upload_part_finish', { upload_id, part_index: index, block_size: String(block.length), md5: digest(block) })
    }
    result = await post('files', { ...body, upload_id })
  }
  const { file_info } = result as { file_info?: string }
  if (!file_info) throw new Error('QQ 未返回群文件凭证')
  return { file_info }
}
