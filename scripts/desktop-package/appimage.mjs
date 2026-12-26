// Linux x64: wrap an extracted Wayland release, keeping its native executable and service tree.
import { execFileSync } from 'node:child_process'
import { constants, copyFileSync, cpSync, mkdirSync, realpathSync, symlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { desktopEntry } from '../linux-desktop.mjs'

export function stageAppDir(source, appdir) {
  const id = 'dev.oneiron.native'
  mkdirSync(appdir)
  cpSync(source, join(appdir, 'usr'), { recursive: true, verbatimSymlinks: true, mode: constants.COPYFILE_FICLONE })
  symlinkSync('usr/bin/oneiron', join(appdir, 'AppRun'))
  copyFileSync(join(appdir, 'usr/lily.png'), join(appdir, `${id}.png`))
  symlinkSync(`${id}.png`, join(appdir, '.DirIcon'))
  writeFileSync(join(appdir, `${id}.desktop`), desktopEntry('oneiron', id))
}

const usage = `node scripts/desktop-package/appimage.mjs --source Oneiron --appdir Oneiron.AppDir
  [--runtime /path/to/runtime-x86_64 --runtime-license /path/to/LICENSE --output Oneiron.AppImage]`

if (import.meta.main ?? (process.argv[1] && realpathSync(process.argv[1]) === import.meta.filename)) {
  const path = { type: 'string' }
  const { values: { source, appdir, runtime, 'runtime-license': license, output, help } } = parseArgs({
    options: { source: path, appdir: path, runtime: path, 'runtime-license': path, output: path, help: { type: 'boolean', short: 'h' } }
  })
  if (help) console.log(usage)
  else {
    if (!source || !appdir || ((runtime || license || output) && !(runtime && license && output))) throw new Error(usage)
    stageAppDir(source, appdir)
    if (output) {
      copyFileSync(license, join(appdir, 'usr/native/licenses/appimage-runtime.txt'))
      // Supplying a local type-2 runtime keeps appimagetool off the download path.
      execFileSync('appimagetool', ['--runtime-file', resolve(runtime), resolve(appdir), resolve(output)], {
        env: { ...process.env, ARCH: 'x86_64' }, stdio: 'inherit'
      })
    }
  }
}
