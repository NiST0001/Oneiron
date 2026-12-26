import { join } from 'node:path'
import { expect, it } from 'vitest'
import { CreationProjects } from '../../../../src/main/creation/projects'
import { editText, textReport } from '../../../../src/main/creation/text-tools'
import { mediaRoot } from '../fixtures'

async function fixture(content: string) {
  const root = await mediaRoot('oneiron-text-tools-')
  const projects = new CreationProjects(join(root, 'profile'))
  const { entry, project } = await projects.create(join(root, 'work'), '写作')
  const open = await projects.edit(entry.id, project.revision, '协作', async (draft, _, texts) => {
    await editText({ entry, project: draft }, 'text.create', { name: '故事', content }, texts)
  })
  const assetId = open.project.assets[0].id
  return { projects, open, assetId }
}

it('读取大纲、全工程搜索和引用均沿文本原稿定位，跳过围栏内标题', async () => {
  const content = '# 故事\n```\n# 示例\n```\n第一章\n@小猫·幼年看向@【旧名#img】\n@【失效#missing】'
  const { open, assetId } = await fixture(content)
  open.project.assets.push({ id: 'img-1', kind: 'image', name: '月亮.png', path: 'assets/月亮.png', folder: '', tags: [], updatedAt: 1 })
  open.project.entities.push({ id: 'cat', typeId: 'animal', name: '小猫', variants: [{ id: 'young', name: '幼年' }],
    values: {}, assetIds: [], description: '', updatedAt: 1 })
  expect(await textReport(open, 'text.read', { assetId })).toMatchObject({ content, name: '故事.md' })
  expect(await textReport(open, 'text.outline', { assetId })).toMatchObject({ outline: [
    { title: '故事', line: 1, level: 1 }, { title: '第一章', line: 5, level: 2 }
  ], stats: { lines: 7, paragraphs: 7 } })
  expect(await textReport(open, 'text.search', { query: '幼年' })).toMatchObject({ matches: [{ assetId, line: 6 }] })
  expect(await textReport(open, 'text.references', { assetId })).toMatchObject({
    assets: [{ assetId: 'img-1', name: '月亮.png', line: 6 }], entities: [{ entityId: 'cat', variantId: 'young', line: 6 }],
    unresolved: [{ line: 7 }]
  })
})

it('按原稿哈希精确替换，重复原文显式全替换，保留字面替换符并可撤销', async () => {
  const { projects, open, assetId } = await fixture('猫\n猫')
  const doc = await textReport(open, 'text.read', { assetId })
  if (!('hash' in doc)) throw new Error('缺少原稿哈希')
  const args = { assetId, base: doc.hash, oldText: '猫', newText: '$&' }
  await expect(editText(open, 'text.replace', args, [])).rejects.toThrow('多处')
  await expect(editText(open, 'text.replace', { ...args, oldText: '狗' }, [])).rejects.toThrow('未找到')
  await expect(editText(open, 'text.create', { name: '故事.txt' }, [])).rejects.toThrow('.md')
  const saved = await projects.edit(open.entry.id, open.project.revision, '协作', async (project, _, texts) => {
    await editText({ entry: open.entry, project }, 'text.replace', { ...args, all: true }, texts)
  })
  expect(await textReport(saved, 'text.read', { assetId })).toMatchObject({ content: '$&\n$&' })
  await expect(editText(saved, 'text.save', { ...args, content: '过期' }, [])).rejects.toThrow('已在磁盘上变更')
  await expect(editText(saved, 'text.replace', args, [])).rejects.toThrow('已在磁盘上变更')
  const undone = await projects.undo(saved.entry.id, saved.project.revision)
  expect(await textReport(undone, 'text.read', { assetId })).toMatchObject({ content: '猫\n猫' })
})
