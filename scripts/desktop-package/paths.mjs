import { join } from 'node:path'

// Staging and signing share the paths resolved by native/gpui/src/installed.rs.
export function desktopPaths(root, platform) {
  const windows = platform === 'win32'
  return {
    executable: join(root, windows ? 'bin/oneiron.exe' : '../../MacOS/Oneiron'),
    node: join(root, windows ? 'node/node.exe' : 'node/bin/node'),
    service: join(root, 'service')
  }
}
