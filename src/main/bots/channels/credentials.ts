import { execFile } from 'node:child_process'
import { randomUUID } from 'node:crypto'

export interface Credentials {
  store(secret: string): Promise<string>
  read(ref: string): Promise<string>
  remove(ref: string): Promise<void>
}

// Pass the secret over stdin. Keep helper diagnostics (which can echo input)
// out of the business reply, process arguments and activity log.
function command(file: string, args: string[], input = '') {
  return new Promise<string>((resolve, reject) => {
    const child = execFile(file, args, { windowsHide: true }, (error, out) => {
      if (!error) return resolve(out.trim())
      if (file !== 'secret-tool') return reject(new Error('系统凭据库不可用'))
      reject(new Error(error.code === 'ENOENT'
        ? '未找到 secret-tool，请安装后重试或使用 env。'
        : '系统凭据库不可用，请启用并解锁 Secret Service 或使用 env。'))
    })
    child.stdin?.on('error', () => { /* execFile reports the process result */ }).end(input)
  })
}

const service = 'oneiron.bot.channel'
const windows = (input: string, protect: boolean) => command('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
  `$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Security; $v=[Console]::In.ReadToEnd(); ` +
  (protect ? '[Convert]::ToBase64String([Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes($v),$null,0))'
    : '[Text.Encoding]::UTF8.GetString([Security.Cryptography.ProtectedData]::Unprotect([Convert]::FromBase64String($v),$null,0))')], input)

export const systemCredentials: Credentials = {
  async store(secret) {
    if (process.platform === 'win32') return 'dpapi:' + await windows(secret, true)
    const ref = randomUUID()
    if (process.platform === 'darwin') {
      // security's interactive mode accepts stdin instead of an argv password.
      const value = Buffer.from(secret).toString('base64')
      await command('/usr/bin/security', ['-i'], `add-generic-password -a ${ref} -s ${service} -w ${value}\n`)
    } else {
      await command('secret-tool', ['store', '--label=Oneiron Message Channel', 'service', service, 'account', ref], secret)
    }
    return ref
  },
  async read(ref) {
    if (ref.startsWith('dpapi:')) return windows(ref.slice(6), false)
    if (process.platform === 'darwin') {
      const value = await command('/usr/bin/security', ['find-generic-password', '-a', ref, '-s', service, '-w'])
      return Buffer.from(value, 'base64').toString()
    }
    return command('secret-tool', ['lookup', 'service', service, 'account', ref])
  },
  async remove(ref) {
    if (ref.startsWith('dpapi:')) return
    if (process.platform === 'darwin') await command('/usr/bin/security', ['delete-generic-password', '-a', ref, '-s', service])
    else await command('secret-tool', ['clear', 'service', service, 'account', ref])
  }
}
