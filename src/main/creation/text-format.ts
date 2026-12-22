import { extname } from 'node:path'
import { TEXT_EXTENSIONS, type TextFormat } from '../../shared/creation-text'

const byExtension = new Map<string, TextFormat>()
for (const [format, extensions] of Object.entries(TEXT_EXTENSIONS) as [TextFormat, readonly string[]][]) {
  for (const extension of extensions) byExtension.set(extension, format)
}

export function textFormat(path: string): TextFormat | undefined {
  return byExtension.get(extname(path).slice(1).toLowerCase())
}

export function textExtension(format: string): string | undefined {
  return (TEXT_EXTENSIONS as Record<string, readonly string[] | undefined>)[format]?.[0]
}
