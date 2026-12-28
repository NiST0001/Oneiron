import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { verifyNativeLicenseEvidence } from '../../scripts/native-license.mjs'

const sha256 = bytes => createHash('sha256').update(bytes).digest('hex')
const text = path => readFileSync(new URL(`../../${path}`, import.meta.url))

// A synthetic snapshot exercises the byte gate only. It is not a package receipt.
function snapshot(extra, refs) {
  const files = [], bytes = new Map()
  const add = (path, component, value) => {
    files.push({ path, component }); bytes.set(path, value)
    return { path, sha256: sha256(value) }
  }
  const metadata = (name, value) => add(`metadata/${name}.json`, 'metadata', Buffer.from(JSON.stringify(value)))
  const cargo = { ecosystem: 'cargo', version: '0.1.0', declared: 'MIT', selected: 'MIT', checksum: '0'.repeat(64), sources: [], files: [] }
  const rootNotice = { ...add('licenses/oneiron.txt', 'license', text('native/licenses/legacy-MIT.txt')), license: 'MIT' }
  const target = { platform: 'linux', arch: 'x64' }
  const components = [{ ...cargo, name: 'test-dependency', id: 'test-dependency', notices: [rootNotice] }]
  if (extra) components.push({ ...cargo, notices: [rootNotice], ...extra, id: extra.name, ...refs(add) })
  metadata('license-evidence', { schemaVersion: 1, target, components })
  metadata('rust-dependencies', [{ name: 'test-dependency', version: cargo.version, license: cargo.declared, checksum: cargo.checksum }])
  metadata('production-dependencies', [])
  return { bytes, verify: () => verifyNativeLicenseEvidence({ ...target, files }, bytes, { sha256, packagePath: path => path }) }
}

test('Oneiron packages carry the pinned MITNC license', () => {
  const license = 'LicenseRef-MITNC-1.0'
  const fixture = snapshot({ ecosystem: 'project', name: 'oneiron', declared: license, selected: license }, add => ({
    notices: [{ ...add('licenses/project.txt', 'license', text('LICENSE')), license }]
  }))
  assert.equal(fixture.verify().status, 'license-evidence-checked')
})

test('GPUI pins Microsoft Terminal and the 0.3.0 WGPU renderer also pins Slug', () => {
  const assemble = (name, version, ecosystem, includeMicrosoft, includeSlug) => snapshot({
    ecosystem, name, version, declared: 'Apache-2.0', selected: 'Apache-2.0',
  }, add => {
    const apache = text(`native/licenses/rust/pkg/${name}-${version}/LICENSE-APACHE`)
    const notices = [{ ...add('licenses/gpui-apache.txt', 'license', apache), license: 'Apache-2.0' }]
    if (includeMicrosoft) notices.push({ ...add('licenses/ms.txt', 'license', text('native/licenses/assets/microsoft-terminal-MIT.txt')), license: 'MIT', supplemental: true })
    if (includeSlug) notices.push({ ...add('licenses/slug.txt', 'license', text('native/licenses/assets/slug-MIT.txt')), license: 'MIT', supplemental: true })
    return { notices }
  })
  for (const [name, version] of [
    ['gpui-pre-wgpu', '0.3.10'], ['gpui-pre-wgpu', '0.3.16'],
    ['gpui', '0.3.0'], ['gpui_renderer_wgpu', '0.3.0'],
  ]) {
    const slug = name === 'gpui_renderer_wgpu'
    for (const ecosystem of ['project', 'cargo']) {
      assert.throws(assemble(name, version, ecosystem, false, slug).verify, /missing pinned notice.*Microsoft Terminal/)
      if (slug) assert.throws(assemble(name, version, ecosystem, true, false).verify, /missing pinned notice.*Slug/)
      const fixture = assemble(name, version, ecosystem, true, slug)
      assert.equal(fixture.verify().status, 'license-evidence-checked')
      fixture.bytes.set('licenses/ms.txt', Buffer.from('substituted text'))
      assert.throws(fixture.verify, /Invalid evidence bytes: licenses\/ms.txt/)
    }
  }
})

test('Naga 31.0.1 pins the selected license, including the updated MIT copyright', () => {
  const assemble = (ecosystem, selected, path) => snapshot({
    ecosystem, name: 'naga', version: '31.0.1', declared: 'MIT OR Apache-2.0', selected,
  }, add => ({ notices: [{ ...add('licenses/naga.txt', 'license', text(path)), license: selected }] }))
  for (const ecosystem of ['project', 'cargo']) {
    assert.equal(assemble(ecosystem, 'MIT', 'native/naga/LICENSE.MIT').verify().status, 'license-evidence-checked')
    assert.equal(assemble(ecosystem, 'Apache-2.0', 'native/naga/LICENSE.APACHE').verify().status, 'license-evidence-checked')
    assert.throws(assemble(ecosystem, 'MIT', 'native/licenses/rust/pkg/naga-30.0.1/LICENSE.MIT').verify, /missing pinned notice.*Naga MIT/)
    assert.throws(assemble(ecosystem, 'Apache-2.0', 'native/gpui-wgpu/LICENSE-APACHE').verify, /missing pinned notice.*Naga Apache/)
  }
})

test('WLR layer-shell file terms are separate from the crate MIT notice', () => {
  const wlr = { name: 'wayland-protocols-wlr', version: '0.3.12' }
  assert.throws(snapshot(wlr, () => ({})).verify, /missing layer-shell attribution/)
  const fixture = snapshot(wlr, add => ({
    attributions: [add('licenses/layer-shell.txt', 'license', text('native/licenses/assets/wayland-wlr-layer-shell-copyright.txt'))],
  }))
  assert.equal(fixture.verify().status, 'license-evidence-checked')
})

test('Plasma scope stays blocked even with a supplied crate MIT notice', () => {
  const fixture = snapshot({ name: 'wayland-protocols-plasma', version: '0.3.12' }, () => ({}))
  assert.throws(fixture.verify, /unresolved redistribution scope.*KDE blur XML/)
})

test('Linux GPUI uses only the Wayland background effect for blur', () => {
  for (const path of ['gpui-linux/Cargo.toml', 'gpui/Cargo.lock', 'gpui-linux/src/linux/wayland/client.rs', 'gpui-linux/src/linux/wayland/window.rs']) {
    assert.doesNotMatch(text('native/' + path).toString(), /wayland[-_]protocols[-_]plasma|org_kde_kwin_blur/)
  }
  assert.match(text('native/gpui-linux/src/linux/wayland/window.rs').toString(), /effect\.set_blur_region/)
  assert.equal(snapshot({ name: 'gpui-pre-linux', version: '0.3.10' }, () => ({})).verify().status, 'license-evidence-checked')
  const linux = snapshot({ name: 'gpui_platform_linux', version: '0.3.0', declared: 'Apache-2.0', selected: 'Apache-2.0' }, add => ({
    notices: [{ ...add('licenses/linux.txt', 'license', text('native/licenses/rust/pkg/gpui_platform_linux-0.3.0/LICENSE-APACHE')), license: 'Apache-2.0' }],
  }))
  assert.equal(linux.verify().status, 'license-evidence-checked')
})
