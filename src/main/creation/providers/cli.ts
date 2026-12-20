import { randomUUID } from 'node:crypto'
import { readdir } from 'node:fs/promises'
import { join } from 'node:path'
import { CommandRunner } from '../../command-runner'
import { localProgram } from '../programs'
import { toolCommand, type creationTools } from '../../external-tools'

export type Runner = (args: string[], input?: string) => Promise<{ exitCode?: number; stdout: string }>

export async function localRunner(binary: typeof creationTools[number]): Promise<Runner> {
  const executable = await localProgram(binary)
  if (!executable) throw new Error(`未找到 ${binary}，请在「设置 → 通用 → 外部工具」指定路径并重启`)
  const command = await toolCommand(binary, executable, [])
  const runner = new CommandRunner()
  return async (args, input) => {
    let stdout = ''
    const result = await runner.run(randomUUID(), { executable: command.executable, args: [...command.args, ...args], cwd: process.cwd(), input }, chunk => {
      if (chunk.stream === 'stdout') stdout += chunk.text
    })
    return { exitCode: result.exitCode, stdout }
  }
}

export async function downloadedFiles(out: string) {
  return (await readdir(out, { recursive: true, withFileTypes: true }))
    .filter(f => f.isFile() && !f.name.endsWith('.json'))
    .map(f => join(f.parentPath, f.name)).sort((a, b) => a.localeCompare(b, 'en', { numeric: true }))
}
