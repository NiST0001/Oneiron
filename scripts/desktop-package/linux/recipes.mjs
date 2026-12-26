// All system packages use the same relocatable tree as the Linux release.
import { createHash } from 'node:crypto'
import { createReadStream, mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { desktopEntry } from '../../linux-desktop.mjs'

const editions = {
  lite: 'Lite', creation: 'Creation', agent: 'Agent', full: 'Full'
}
const systemName = edition => edition === 'lite' ? 'oneiron' : `oneiron-${edition}`
const id = 'dev.oneiron.native'
const desktopFile = `${id}.desktop`
const desktop = desktopEntry('/usr/bin/oneiron', id)

export function linuxPackages(tag, repository, revision = '1') {
  const version = /^v?(\d+\.\d+\.\d+)$/.exec(tag)?.[1]
  if (!version || !/^[1-9]\d*$/.test(revision)) throw new Error('需要正式版标签 vX.Y.Z 和正整数打包修订')
  const url = `https://github.com/${repository}`
  return Object.entries(editions).map(([edition, label]) => {
    const name = systemName(edition)
    const base = `Oneiron-${version}-${edition}-linux`
    const archive = `${base}-x64.tar.gz`
    return {
      name, edition, version, revision, url, archive, source: `${url}/releases/download/${tag}/${archive}`,
      deb: `${base}-amd64.deb`, rpm: `${base}-x86_64.rpm`, aur: `${name}-bin`,
      description: `Oneiron ${label} - Wayland desktop for the Pi coding agent`,
      creation: edition === 'creation' || edition === 'full',
      conflicts: Object.keys(editions).map(systemName).filter(other => other !== name)
    }
  })
}

export async function sha256File(file) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  return hash.digest('hex')
}

// Inline these same steps in the PKGBUILD. None of the formats run a per-user installer.
export const layout = (stage = 'cp -a --no-preserve=ownership') => `install -d "$pkgdir/opt" "$pkgdir/usr/bin"
${stage} "$srcdir/Oneiron" "$pkgdir/opt/oneiron"
ln -s /opt/oneiron/bin/oneiron "$pkgdir/usr/bin/oneiron"
install -Dm644 "$srcdir/${desktopFile}" "$pkgdir/usr/share/applications/${desktopFile}"
install -Dm644 "$pkgdir/opt/oneiron/lily.png" "$pkgdir/usr/share/pixmaps/${id}.png"
install -Dm644 "$pkgdir/opt/oneiron/LICENSE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE"`

export function writeAur(pkg, checksum, dir, maintainer) {
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, desktopFile), desktop)
  const desktopHash = createHash('sha256').update(desktop).digest('hex')
  const media = pkg.creation ? "\n            'ffmpeg: media editing and playback'\n            'sdl2-compat: audio playback'" : ''
  writeFileSync(join(dir, 'PKGBUILD'), `# Maintainer: ${maintainer}
pkgname=${pkg.aur}
pkgver=${pkg.version}
pkgrel=${pkg.revision}
pkgdesc='${pkg.description}'
arch=('x86_64')
url='${pkg.url}'
license=('LicenseRef-MITNC-1.0')
depends=('glibc' 'gcc-libs' 'wayland' 'libxkbcommon' 'fontconfig' 'vulkan-icd-loader' 'git' 'xdg-utils')
optdepends=('libnotify: desktop notifications'
            'libheif: HEIF and AVIF previews'${media})
provides=("oneiron=$pkgver")
conflicts=('oneiron')
options=('!strip' '!debug')
source=('${pkg.source}' '${desktopFile}')
sha256sums=('${checksum}'
            '${desktopHash}')

package() {
  ${layout().replaceAll('\n', '\n  ')}
}
`)
  return join(dir, desktopFile)
}
