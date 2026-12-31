import { readFileSync } from 'node:fs'
import { Script, runInNewContext } from 'node:vm'
import { expect, it } from 'vitest'

it('parses the whole mind tree and resolves every mechanism and six-station circuit', () => {
  const html = readFileSync(new URL('../../../../docs/mind-tree.html', import.meta.url), 'utf8')
  const script = html.split('<script>')[1]!.split('</script>')[0]!
  new Script(script)
  const data = (name: string, end: string) =>
    runInNewContext('const item = ' + script.split('const ' + name + '=')[1]!.split(end)[0]! + '\n;item')
  const tree = data('tree', 'const $=')
  const tips = data('tips', 'const circuits=')
  const circuits = data('circuits', 'const circuitPage=')
  const ids = new Set<string>()
  for (const group of tree) for (const row of group[4]) {
    ids.add(row[0])
    for (const part of row[5].split('|')) {
      const name = part.replace(/^\\*[^:]+:|^!/, '')
      expect(tips[row[0]][name], row[0] + ' ' + name).toBeDefined()
    }
  }
  for (const [name, , , , steps] of circuits) {
    expect(steps, name).toHaveLength(6)
    for (const [id] of steps) expect(ids.has(id), id).toBe(true)
  }
})
