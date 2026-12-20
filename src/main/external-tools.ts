import { constants } from 'node:fs'
import { access, readFile, readdir } from 'node:fs/promises'
import { homedir } from 'node:os'
import { posix, win32 } from 'node:path'

export const creationTools = ['jimeng-novel', 'kling', 'vidu-cli', 'mmx', 'bl', 'pixverse', 'genmedia', 'replicate', 'evolink', 'comfy', 'elevenlabs'] as const
export const toolNames = [...creationTools, 'ffmpeg', 'ffprobe', 'ffplay', 'git', 'python'] as const
export type ToolName = typeof toolNames[number]
export type ToolPaths = Partial<Record<ToolName, string>>
export const gitExecutable = () => process.env.ONEIRON_GIT_EXECUTABLE || 'git'

// GUI launchers often skip shell startup files. Search versioned NVM installs last.
async function* linuxCliDirs() {
  const { env } = process
  const home = homedir()
  const pnpm = env.PNPM_HOME || posix.join(env.XDG_DATA_HOME || posix.join(home, '.local/share'), 'pnpm')
  const prefix = env.npm_config_prefix || env.NPM_CONFIG_PREFIX
  if (prefix) yield posix.join(prefix, 'bin')
  if (env.NVM_BIN) yield env.NVM_BIN
  yield posix.join(home, '.npm-global/bin')
  yield posix.join(home, '.npm/bin')
  yield pnpm
  yield posix.join(pnpm, 'bin')
  yield posix.join(env.BUN_INSTALL || posix.join(home, '.bun'), 'bin')
  yield posix.join(home, '.genmedia/bin')
  yield posix.join(home, '.genmedia')
  const versions = posix.join(env.NVM_DIR || posix.join(home, '.nvm'), 'versions/node')
  const names = await readdir(versions).catch(() => [])
  for (const name of names.sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))) {
    yield posix.join(versions, name, 'bin')
  }
}

/** Keep the inherited defaults available when a user clears a saved override before restarting. */
export async function findTool(tool: ToolName, override?: string): Promise<string | undefined> {
  const { platform, env } = process
  const windows = platform === 'win32'
  const path = windows ? win32 : posix
  const variable = tool === 'git' ? 'ONEIRON_GIT_EXECUTABLE' : tool === 'python' ? 'PYTHON'
    : tool === 'vidu-cli' ? 'ONEIRON_CREATION_VIDU' : tool === 'jimeng-novel' ? 'ONEIRON_CREATION_JIMENG' : `ONEIRON_CREATION_${tool.toUpperCase()}`
  const configured = override === undefined ? env[variable] : override || (env[`ONEIRON_DEFAULT_${variable}`] ?? env[variable])
  if (configured && path.isAbsolute(configured)) return configured
  const media = tool === 'ffmpeg' || tool === 'ffprobe' || tool === 'ffplay'
  const searchPath = tool === 'python' && override === '' ? env.ONEIRON_DEFAULT_TOOL_PATH ?? env.PATH : env.PATH
  const dirs = (searchPath ?? '').split(path.delimiter).filter(Boolean)
  if (media && platform === 'linux') dirs.unshift('/usr/bin')
  const npm = creationTools.some(name => name === tool)
  if (npm) {
    dirs.push(path.join(homedir(), '.local', 'bin'))
    if (windows && env.APPDATA) dirs.push(path.join(env.APPDATA, 'npm'))
  }
  if (platform === 'darwin') dirs.push('/opt/homebrew/bin', '/usr/local/bin')
  const files = windows ? (npm ? [`${tool}.exe`, `${tool}.cmd`] : [`${tool}.exe`])
    : tool === 'python' ? ['python3', 'python'] : [tool]
  async function* candidates() {
    yield* new Set(dirs)
    if (npm && platform === 'linux') yield* linuxCliDirs()
  }
  for await (const dir of candidates()) for (const name of files) {
    const file = path.resolve(windows ? dir.replace(/^"(.*)"$/, '$1') : dir, name)
    if (windows && tool === 'python' && /\\Microsoft\\WindowsApps\\python\.exe$/i.test(file)) continue
    try { await access(file, windows ? constants.F_OK : constants.X_OK) } catch { continue }
    return file
  }
}

/** npm's shim points to a JS entry relative to %dp0%. Pass the original argv to Node, never through cmd.exe. */
export async function toolCommand(tool: ToolName, file: string, args: string[]) {
  if (!creationTools.some(name => name === tool) || process.platform !== 'win32' || !/\.cmd$/i.test(file)) return { executable: file, args }
  const shim = await readFile(file, 'utf8')
  const entry = /"%(?:dp0%|~dp0)[\\/]?([^"\r\n]+)"\s+%\*/i.exec(shim)?.[1]
  if (!entry) throw new Error(`无法识别 npm 启动器，请选择 ${tool}.exe 或 npm 生成的 .cmd`)
  const script = win32.resolve(win32.dirname(file), entry)
  await access(script)
  return { executable: process.execPath, args: [script, ...args] }
}
