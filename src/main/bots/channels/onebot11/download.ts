import { open, unlink } from 'node:fs/promises'

// Only remove a file created by this attempt. A failed exclusive open leaves existing files intact.
export async function downloadFile(path: string, data: Buffer | AsyncIterable<Uint8Array>, signal: AbortSignal) {
  const file = await open(path, 'wx')
  try {
    try { await file.writeFile(data, { signal }) }
    finally { await file.close() }
    signal.throwIfAborted()
  } catch (error) {
    await unlink(path)
    throw error
  }
}
