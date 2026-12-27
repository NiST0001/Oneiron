// Pi appends a separate hint paragraph to the first text block before inline images.
const dimensions = /^\[Image: original \d+x\d+, displayed at \d+x\d+\. Multiply coordinates by \d+\.\d{2} to map to original image\.\]$/

export function userDisplayParts(parts: readonly unknown[]): readonly unknown[] {
  const first = parts[0]
  if (!first || typeof first !== 'object' || !('type' in first) || first.type !== 'text'
    || ('redacted' in first && first.redacted === true)
    || !('text' in first) || typeof first.text !== 'string') return parts
  const at = first.text.lastIndexOf('\n\n[Image')
  if (at < 0 || !parts.some(part => part && typeof part === 'object' && 'type' in part && part.type === 'image')) return parts
  const hints = first.text.slice(at + 2).split('\n')
  if (!hints.every(line => dimensions.test(line) || /^\[Image converted from \S+ to \S+\.\]$/.test(line))) return parts
  const kept = hints.filter(line => !dimensions.test(line))
  if (kept.length === hints.length) return parts
  const text = first.text.slice(0, at) + (kept.length ? `\n\n${kept.join('\n')}` : '')
  return [{ ...first, text }, ...parts.slice(1)]
}
