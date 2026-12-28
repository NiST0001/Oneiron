// Fixed inputs from the current source audit. All notice and attribution refs
// must already have been checked against the candidate's actual byte snapshot.
const oneiron = [['LicenseRef-MITNC-1.0', 'Oneiron project license', '5717d5693a88a789cc1787ca1426de1f703937fa56eb2fc3e12cd88928956563']]
const gpuiText = [
  ['Apache-2.0', 'GPUI Apache text', '752daf2fb234ca4a1fa372c073fe127f44b7b90fd2529ae44273a64f9d53da7a'],
  ['MIT', 'Microsoft Terminal text rendering adaptation', '7df20dcdf9197e9945c14858d41c60f11b52b93e5b69e2b63416b874d598d322', true],
]
const gpuiWgpu = [
  ...gpuiText,
  ['MIT', 'Eric Lengyel Slug shader adaptation', '5014be70ff9d6d4fda73ea133495a634eb3f0490b8590356daa486b3a8994194', true],
]
const pins = {
  'oneiron@0.1.0': oneiron,
  'oneiron-native-dev@0.1.0': oneiron,
  'oneiron-raytrace-lab@0.1.0': oneiron,
  'oneiron-ui@0.1.0': oneiron,
  'oneiron-files@0.1.0': oneiron,
  'gpui-pre-wgpu@0.3.10': gpuiText,
  'gpui-pre-wgpu@0.3.16': gpuiText,
  'gpui@0.3.0': gpuiText,
  'gpui_renderer_wgpu@0.3.0': gpuiWgpu,
  'naga@31.0.1': [
    ['MIT', 'Naga MIT text (2026)', 'f427ebe372a8ed2317b681a2ff8ff8a58ba98e64921e7d9428ea36ec7c2cbe25'],
    ['Apache-2.0', 'Naga Apache text', 'a6cba85bc92e0cff7a450b1d873c0eaa2e9fc96bf472df0247a26bec77bf3ff9'],
  ],
  'wayland-protocols@0.32.13': [
    ['MIT', 'Wayland protocols COPYING', 'f1a2b233e8a9a71c40f4aa885be08a0842ac85bb8588703c1dd7e6e6502e3124'],
    ['MIT', 'Wayland xdg-shell copyright', '08fd771f993367ab945922838e5ef68bc58202eca5da64709ce5fe69af956e7d'],
  ],
  '@earendil-works/pi-mcp@1.4.0': [
    ['MIT', 'Pi 1.4.0 root license', '4f6a1985796db5225e3b1e59972bd47e07a27a0748427cb3d3c8fbf39f9311f0'],
    ['MIT', 'Pi MCP bundled SDK notice', '5e13dbbc1d120fc2a03cecde7c91424ae2d7de11b63d58ded2f4431e261ee50d', true],
  ],
}

export function verifyKnownNativeNotices(component) {
  const { ecosystem, name, version, notices } = component
  const id = `${name}@${version}`
  // Older builds with the Plasma bindings still require separate review.
  if (ecosystem === 'cargo' && id === 'wayland-protocols-plasma@0.3.12') {
    throw new Error('License evidence: unresolved redistribution scope: wayland-protocols-plasma@0.3.12 KDE blur XML (LGPL-2.1-or-later) and generated bindings')
  }
  const isFork = (pins[id] === gpuiText || pins[id] === gpuiWgpu || id === 'naga@31.0.1') && ['project', 'cargo'].includes(ecosystem)
  const isWayland = id === 'wayland-protocols@0.32.13' && ecosystem === 'cargo'
  const isMcp = id === '@earendil-works/pi-mcp@1.4.0' && ecosystem === 'npm'
  const required = isFork || isWayland || isMcp || (ecosystem === 'project' && pins[id] === oneiron) ? pins[id] : []
  // Naga offers MIT OR Apache-2.0. Pin the chosen branch, not a supplemental alternative.
  const nagaLicense = isFork && id === 'naga@31.0.1' ? component.selected.replace(/[()\s]/g, '') : null
  if (nagaLicense !== null && !required.some(([license]) => license === nagaLicense)) {
    throw new Error(`License evidence: invalid Naga license branch for ${id}`)
  }
  for (const [license, description, sha256, supplemental] of required) {
    if (nagaLicense && nagaLicense !== license) continue
    if (!notices.some(n => n.license === license && n.sha256 === sha256 && (!supplemental || n.supplemental === true))) {
      throw new Error(`License evidence: missing pinned notice for ${id}: ${description}`)
    }
  }
  // Preserve the XML's exact terms separately from the crate's SPDX branch.
  if (ecosystem === 'cargo' && id === 'wayland-protocols-wlr@0.3.12' &&
      !component.attributions?.some(n => n.sha256 === '6a7c254b83fdeab39a53e1522a529fd05751e6f5eb794679740bb9393a43db3e')) {
    throw new Error(`License evidence: missing layer-shell attribution for ${id}`)
  }
}
