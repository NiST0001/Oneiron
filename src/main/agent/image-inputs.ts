import { constants } from 'node:fs'
import * as fs from 'node:fs/promises'

export interface ImageInputFileStat {
  dev: number | bigint
  ino: number | bigint
  size: number | bigint
  mtimeNs: number | bigint
  ctimeNs: number | bigint
  isDirectory(): boolean
  isFile(): boolean
  isSymbolicLink(): boolean
}
export interface ImageInputFileHandle {
  stat(): Promise<ImageInputFileStat>
  read(bytes: Uint8Array, offset: number, length: number, position: number): Promise<{ bytesRead: number }>
  close(): Promise<void>
}
export interface ImageInputFileSystem {
  realpath(path: string): Promise<string>
  lstat(path: string): Promise<ImageInputFileStat>
  open(path: string, flags: number): Promise<ImageInputFileHandle>
}
const localFiles: ImageInputFileSystem = {
  realpath: path => fs.realpath(path),
  lstat: path => fs.lstat(path, { bigint: true }),
  open: async (path, flags) => {
    const handle = await fs.open(path, flags)
    return { stat: () => handle.stat({ bigint: true }),
      read: (bytes, offset, length, position) => handle.read(bytes, offset, length, position), close: () => handle.close() }
  }
}

/** Ordinary local read. Follow the selected real path and join the actual FD close. */
export async function readImageInputFile(path: string, files: ImageInputFileSystem = localFiles,
  check: () => void = () => {}): Promise<Uint8Array> {
  const source = await files.realpath(path)
  check()
  let handle: ImageInputFileHandle | undefined
  try {
    handle = await files.open(source, constants.O_RDONLY)
    check()
    if (!(await handle.stat()).isFile()) throw new Error('Input is not a file')
    check()
    const chunks: Buffer[] = []
    let position = 0
    for (;;) {
      const buffer = Buffer.alloc(64 * 1024)
      const { bytesRead } = await handle.read(buffer, 0, buffer.length, position)
      check()
      if (!Number.isSafeInteger(bytesRead) || bytesRead < 0 || bytesRead > buffer.length) throw new Error('Invalid input read')
      if (!bytesRead) break
      chunks.push(buffer.subarray(0, bytesRead))
      position += bytesRead
    }
    return Buffer.concat(chunks, position)
  } finally {
    if (handle) await handle.close()
  }
}
