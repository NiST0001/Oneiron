// Synthetic archives and workflow contracts only. No packaging tools, installs or uploads.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { parse } from 'yaml'
import { debControl, prepareLinux, rpmSpec } from '../../scripts/desktop-package/linux/packages.mjs'
import { linuxPackages } from '../../scripts/desktop-package/linux/recipes.mjs'
import { desktopEntry } from '../../scripts/linux-desktop.mjs'

const repo = 'example/Oneiron'
const tag = 'v1.2.3'
const packages = linuxPackages(tag, repo, '2')
const hash = data => createHash('sha256').update(data).digest('hex')
const workflow = file => parse(readFileSync(new URL(`../../.github/workflows/${file}.yml`, import.meta.url), 'utf8'))

test('four AUR recipes point to the corresponding public tarballs and the native system entry', async t => {
  const archives = mkdtempSync(join(tmpdir(), 'oneiron-aur-'))
  t.after(() => rmSync(archives, { recursive: true, force: true }))
  const output = join(archives, 'staged')
  const editions = workflow('desktop-installers').jobs.linux.strategy.matrix.include.flatMap(row => [row.edition, row.bundled])
  assert.deepEqual(packages.map(pkg => pkg.edition).sort(), editions.sort())
  assert.deepEqual(packages.map(pkg => pkg.aur), ['oneiron-bin', 'oneiron-creation-bin', 'oneiron-agent-bin', 'oneiron-full-bin'])
  for (const edition of editions) writeFileSync(join(archives, `Oneiron-1.2.3-${edition}-linux-x64.tar.gz`), edition)
  await prepareLinux({ tag, archives, output, revision: '2', aurOnly: true }, { GITHUB_REPOSITORY: repo })
  for (const pkg of packages) {
    const read = file => readFileSync(join(output, 'aur', pkg.aur, file), 'utf8')
    const desktop = read('dev.oneiron.native.desktop')
    const recipe = read('PKGBUILD')
    assert.equal(desktop, desktopEntry('/usr/bin/oneiron', 'dev.oneiron.native'))
    assert.ok(recipe.includes(`https://github.com/${repo}/releases/download/${tag}/${pkg.archive}`))
    assert.ok(recipe.includes(hash(pkg.edition)) && recipe.includes(hash(desktop)))
    assert.match(recipe, /pkgver=1\.2\.3\npkgrel=2/)
    assert.match(recipe, /provides=\("oneiron=\$pkgver"\)\nconflicts=\('oneiron'\)/)
    assert.ok(recipe.includes('ln -s /opt/oneiron/bin/oneiron "$pkgdir/usr/bin/oneiron"'))
    assert.doesNotMatch(recipe, /--install-desktop|SKIP/)
  }
})

test('DEB and RPM metadata keep the same editions, dependencies, conflicts and revision', () => {
  assert.equal(new Set(packages.flatMap(pkg => [pkg.deb, pkg.rpm])).size, 8)
  for (const pkg of packages) {
    assert.equal(pkg.deb, `Oneiron-1.2.3-${pkg.edition}-linux-amd64.deb`)
    assert.equal(pkg.rpm, `Oneiron-1.2.3-${pkg.edition}-linux-x86_64.rpm`)
    const deb = debControl(pkg, 'Maintainer <maintainer@example.org>')
    const rpm = rpmSpec(pkg)
    assert.match(deb, /Version: 1\.2\.3-2\nArchitecture: amd64/)
    assert.match(rpm, /Version: 1\.2\.3\nRelease: 2/)
    assert.match(rpm, /BuildArch: x86_64/)
    for (const meta of [deb, rpm]) {
      assert.ok(meta.includes(`Conflicts: ${packages.filter(other => other !== pkg).map(other => other.name).join(', ')}`))
      assert.equal(meta.includes('ffmpeg'), ['creation', 'full'].includes(pkg.edition))
    }
  }
})

test('preview is the manual default; only explicit release targets can write', () => {
  const { on, permissions, jobs } = workflow('linux-packages')
  assert.equal(on.workflow_dispatch.inputs.mode.default, 'preview')
  assert.deepEqual(on.release.types, ['published'])
  assert.match(jobs.prepare.if, /!github.event.release.prerelease.*vars.LINUX_PACKAGES_AUTO/)
  assert.deepEqual(permissions, { contents: 'read' })
  assert.deepEqual(jobs.packages.permissions, { contents: 'write' })
  assert.doesNotMatch(JSON.stringify(jobs.prepare), /secrets\.|gh release upload|git push/)
  assert.equal(jobs.prepare.steps.find(step => step.with?.name === 'aur-recipes').with['include-hidden-files'], true)
  for (const target of ['aur', 'packages']) {
    assert.equal(jobs[target].if, `needs.prepare.outputs.mode == '${target}' || needs.prepare.outputs.mode == 'all'`)
  }
})
