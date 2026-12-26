// Package published Linux x64 archives. No rebuild, installation, or execution of the payload.
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { layout, linuxPackages, sha256File, writeAur } from './recipes.mjs'

export function debControl(pkg, maintainer) {
  return `Package: ${pkg.name}
Version: ${pkg.version}-${pkg.revision}
Architecture: amd64
Section: devel
Priority: optional
Maintainer: ${maintainer}
Homepage: ${pkg.url}
Depends: libc6, libgcc-s1, libstdc++6, libwayland-client0, libxkbcommon0, libfontconfig1, libvulkan1, git, xdg-utils
Suggests: libnotify-bin, libheif1${pkg.creation ? ', ffmpeg, libsdl2-2.0-0' : ''}
Conflicts: ${pkg.conflicts.join(', ')}
Description: ${pkg.description}
`
}

export function rpmSpec(pkg) {
  // Keep the bundled Node, PTY, and optional PostgreSQL/Python binaries and their RPATHs intact.
  return `%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: ${pkg.name}
Version: ${pkg.version}
Release: ${pkg.revision}
Summary: ${pkg.description}
License: LicenseRef-MITNC-1.0
URL: ${pkg.url}
BuildArch: x86_64
AutoReqProv: no
Requires: glibc, libgcc, libstdc++, libwayland-client, libxkbcommon, fontconfig, vulkan-loader, git, xdg-utils
Suggests: libnotify, libheif${pkg.creation ? ', ffmpeg, SDL2' : ''}
Conflicts: ${pkg.conflicts.join(', ')}

%description
${pkg.description}

%install
mkdir -p "%{buildroot}"
cp -a "%{_topdir}/payload/." "%{buildroot}/"

%files
%defattr(-,root,root,-)
/opt/oneiron
/usr/bin/oneiron
/usr/share/applications/dev.oneiron.native.desktop
/usr/share/pixmaps/dev.oneiron.native.png
%license /usr/share/licenses/%{name}
`
}

function buildPair(pkg, archive, desktop, output, maintainer) {
  const work = mkdtempSync(join(tmpdir(), 'oneiron-linux-'))
  const root = join(work, 'payload')
  const run = (tool, args) => execFileSync(tool, args, { cwd: work, stdio: 'inherit' })
  try {
    run('tar', ['-xzf', archive])
    copyFileSync(desktop, join(work, basename(desktop)))
    // The extracted archive is private to this pair. Move the large agent runtime once.
    execFileSync('bash', ['-ec', layout('mv')], {
      env: { ...process.env, srcdir: work, pkgdir: root, pkgname: pkg.name }, stdio: 'inherit'
    })
    writeFileSync(join(work, 'oneiron.spec'), rpmSpec(pkg))
    run('rpmbuild', ['-bb', '--define', `_topdir ${work}`, '--define', `_rpmdir ${output}`,
      '--define', `_rpmfilename ${pkg.rpm}`, 'oneiron.spec'])
    const doc = join(root, 'usr/share/doc', pkg.name)
    mkdirSync(doc, { recursive: true })
    copyFileSync(join(root, 'opt/oneiron/LICENSE'), join(doc, 'copyright'))
    mkdirSync(join(root, 'DEBIAN'))
    writeFileSync(join(root, 'DEBIAN/control'), debControl(pkg, maintainer))
    run('dpkg-deb', ['--root-owner-group', '-Zxz', '-z3', '--build', root, join(output, pkg.deb)])
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}

export async function prepareLinux({ tag, archives, output, revision, aurOnly = false }, env = process.env) {
  const repository = env.GITHUB_REPOSITORY || 'NiST0001/Pion'
  const owner = repository.split('/')[0]
  const maintainer = `${env.AUR_USERNAME || owner} <${env.AUR_EMAIL || `${owner}@users.noreply.github.com`}>`
  const packages = linuxPackages(tag, repository, revision)
  const dest = join(resolve(output), 'packages')
  const sums = []
  mkdirSync(output)
  if (!aurOnly) mkdirSync(dest)
  for (const pkg of packages) {
    const archive = resolve(archives, pkg.archive)
    const desktop = writeAur(pkg, await sha256File(archive), join(output, 'aur', pkg.aur), maintainer)
    if (aurOnly) continue
    buildPair(pkg, archive, desktop, dest, maintainer)
    for (const file of [pkg.deb, pkg.rpm]) sums.push(`${await sha256File(join(dest, file))}  ${file}`)
  }
  if (!aurOnly) writeFileSync(join(dest, 'Oneiron-linux-packages.sha256'), sums.join('\n') + '\n')
}

if (import.meta.main) {
  const string = { type: 'string' }
  const { values: { tag, archives, output, revision, 'aur-only': aurOnly } } = parseArgs({
    options: { tag: string, archives: string, output: string, revision: string, 'aur-only': { type: 'boolean' } }
  })
  if (!tag || !archives || !output) throw new Error('需要 --tag vX.Y.Z --archives ARCHIVES --output NEW_DIR [--revision N] [--aur-only]')
  await prepareLinux({ tag, archives, output, revision, aurOnly })
}
