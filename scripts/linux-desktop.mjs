// Shared by the source installer and an explicit --install-desktop in a relocated archive.
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, realpathSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { isAbsolute, join } from 'node:path'

export function dataHome() {
  const xdg = process.env.XDG_DATA_HOME
  return xdg && isAbsolute(xdg) ? xdg : join(homedir(), '.local/share')
}

const desktopString = value => value.replaceAll('\\', '\\\\').replaceAll('\n', '\\n').replaceAll('\r', '\\r').replaceAll('\t', '\\t')
export function desktopEntry(launcher, icon) {
  // GIO checks the first executable before expanding %% field escapes.
  const quoted = launcher.replace(/[\\"$`]/g, '\\$&').replaceAll('%', '%%')
  const exec = /^[\w./-]+$/.test(launcher) ? launcher : `/usr/bin/env "${quoted}"`
  return `[Desktop Entry]
Type=Application
Name=Oneiron
GenericName=AI Coding Workbench
Comment=GPUI desktop client for the Pi coding agent
Comment[zh_CN]=基于 GPUI 的 Pi 编程助手桌面客户端
Exec=${desktopString(exec)}
Icon=${desktopString(icon)}
Terminal=false
Categories=Development;
Keywords=ai;coding;agent;pi;gpui;
StartupWMClass=dev.oneiron.native
`
}

export function registerDesktop(data, launcher, icon) {
  const menus = join(data, 'applications')
  mkdirSync(menus, { recursive: true })
  const entry = desktopEntry(launcher, icon)
  writeFileSync(join(menus, 'oneiron.desktop'), entry)
  // Match the Wayland app_id without adding a second menu item.
  writeFileSync(join(menus, 'dev.oneiron.native.desktop'), entry + 'NoDisplay=true\n')
  spawnSync('update-desktop-database', [menus], { stdio: 'inherit' })
  return entry
}

if (import.meta.main ?? (process.argv[1] && realpathSync(process.argv[1]) === import.meta.filename)) {
  const root = join(import.meta.dirname, '..')
  const data = dataHome()
  const { APPIMAGE, APPDIR } = process.env
  const icon = join(root, 'lily.png')
  if (APPIMAGE && APPDIR && join(APPDIR, 'usr') === root) {
    // The mount disappears on exit. Point the menu at the image and keep a local icon.
    const dest = join(data, 'oneiron')
    mkdirSync(dest, { recursive: true })
    const saved = join(dest, 'appimage.png')
    copyFileSync(icon, saved)
    registerDesktop(data, APPIMAGE, saved)
  } else registerDesktop(data, join(root, 'bin/oneiron'), icon)
  console.log('已将 Oneiron 添加到应用菜单。')
}
