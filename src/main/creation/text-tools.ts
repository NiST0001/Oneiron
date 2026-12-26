import { extname } from 'node:path'
import type { CreationProject, EntityRef, OpenProject } from '../../shared/creation'
import { assetMentions, mentions } from './entities'
import { applyTextEdit, readTextAsset, type TextSaved, type TextWrite } from './texts'

// Keep headings and section counts aligned with GPUI creation/text/outline.rs.
function heading(text: string) {
  const atx = /^(#{1,6})\s+(.+)/u.exec(text)
  if (atx) {
    const title = atx[2].replace(/#+$/, '').trimEnd()
    if (title) return { level: atx[1].length, title }
  }
  if (text.length > 96 || [...text].length > 48 || /[，。；！？,;!?]/u.test(text)) return
  const chapter = /^第[零〇一二三四五六七八九十百千万两０-９0-9]+([卷部集篇章幕回节])(?![的是])/u.exec(text)
  if (chapter) return { level: '卷部'.includes(chapter[1]) ? 1 : 2, title: text }
  if (/^(?:序章|序幕|楔子|引子|尾声|后记|番外|终章)(?![的是])|^(?:prologue|epilogue|interlude)(?=$|[\s:：])/iu.test(text)) return { level: 1, title: text }
  if (/^chapter(?=$|[\s:：])/iu.test(text)) return { level: 2, title: text }
}

function outlineReport(content: string) {
  const outline: { line: number; level: number; title: string; words: number }[] = []
  const sections: { index: number; start: number }[] = []
  let chars = 0, paragraphs = 0, fence = ''
  const lines = content.split('\n')
  if (!lines.at(-1)) lines.pop()
  for (const [index, line] of lines.entries()) {
    const text = line.trim()
    let count = 0
    for (const char of text) if (!/\s/u.test(char)) count++
    const marker = text.startsWith('```') || text.startsWith('~~~') ? text[0] : ''
    if (marker) fence = fence === marker ? '' : fence || marker
    else if (!fence && text) {
      const item = heading(text)
      if (item) {
        while (sections.length && outline[sections.at(-1)!.index].level >= item.level) {
          const parent = sections.pop()!
          outline[parent.index].words = chars - parent.start
        }
        sections.push({ index: outline.length, start: chars + count })
        outline.push({ ...item, line: index + 1, words: 0 })
      }
    }
    if (text) paragraphs++
    chars += count
  }
  for (const { index, start } of sections) outline[index].words = chars - start
  return { outline, stats: { chars, lines: lines.length, paragraphs, minutes: Math.ceil(chars / 300) } }
}

function references(project: CreationProject, content: string) {
  const assets: { line: number; assetId: string; name: string }[] = []
  const entities: (EntityRef & { line: number })[] = []
  const unresolved: { line: number; message: string }[] = []
  for (const [i, text] of content.split('\n').entries()) {
    const line = i + 1
    for (const [prompt] of text.matchAll(/@【[^【】]*】|(?<![\w@])@〔[^〔〕]*〕|(?<![\w@])@(?=[^\s@])[^@]+/gu)) {
      try {
        if (prompt.startsWith('@【')) {
          assetMentions(project, prompt, asset => {
            assets.push({ line, assetId: asset.id, name: asset.name })
            return ''
          })
        } else {
          mentions(project, { prompt }, ref => entities.push({ line, ...ref }), () => '')
        }
      } catch (error) {
        unresolved.push({ line, message: (error as Error).message })
      }
    }
  }
  return { assets, entities, unresolved }
}

export async function textReport(open: OpenProject, op: string, args: Record<string, unknown>) {
  if (op === 'text.search') {
    const query = args.query
    if (typeof query !== 'string' || !query || /[\r\n]/.test(query)) throw new Error('请提供单行搜索词 query')
    const ids = args.assetId === undefined ? open.project.assets.filter(a => a.kind === 'text').map(a => a.id) : [String(args.assetId)]
    const matches: { assetId: string; name: string; hash: string; line: number; text: string }[] = []
    for (const assetId of ids) {
      const { name, hash, content } = await readTextAsset(open, assetId)
      for (const [index, text] of content.split('\n').entries()) {
        if (text.includes(query)) matches.push({ assetId, name, hash, line: index + 1, text })
      }
    }
    return { matches }
  }
  const document = await readTextAsset(open, String(args.assetId))
  if (op === 'text.read') return document
  const { assetId, name, hash, content } = document
  if (op === 'text.outline') return { assetId, name, hash, ...outlineReport(content) }
  if (op === 'text.references') return { assetId, name, hash, ...references(open.project, content) }
  throw new Error(`未知文本操作：${op}`)
}

export async function editText(open: OpenProject, op: string, args: Record<string, unknown>, texts: TextWrite[]): Promise<TextSaved> {
  if (op === 'text.create') {
    const extension = extname(String(args.name ?? '').trim()).toLowerCase()
    if (extension && extension !== '.md') throw new Error('新建文本请使用 .md 扩展名')
    return applyTextEdit(open, op, { ...args, format: 'md' }, texts)
  }
  if (op !== 'text.replace') return applyTextEdit(open, op, args, texts)
  const { oldText, newText, all } = args
  if (typeof oldText !== 'string' || !oldText || typeof newText !== 'string') throw new Error('请提供非空 oldText 和替换内容 newText')
  const { content, hash } = await readTextAsset(open, String(args.assetId))
  if (args.base !== hash) throw new Error('文本已在磁盘上变更，请重新读取后再保存')
  const index = content.indexOf(oldText)
  if (index < 0) throw new Error('未找到完全匹配的原文')
  if (all !== true && content.indexOf(oldText, index + 1) >= 0) throw new Error('原文匹配多处，请补充上下文或指定 all: true')
  return applyTextEdit(open, 'text.save', { ...args, content: content.replaceAll(oldText, () => newText) }, texts)
}
