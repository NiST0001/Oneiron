// Window operations that can finish against an immutable project after earlier
// writes settle. Other read-only reports may still need the project queue.
export function parallelSnapshot(op: string, actor: boolean) {
  return !actor && (op === 'generate.preview' || op === 'providers.models'
    || op === 'clip.thumbnails' || op === 'assets.duplicates' || op === 'proxies.build')
}
