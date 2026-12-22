// Open text formats supported by the creation workbench. Extensions are lowercase without dots.
export type TextFormat = 'markdown' | 'plain' | 'rst' | 'org' | 'asciidoc' | 'latex'
  | 'csv' | 'tsv' | 'json' | 'yaml' | 'toml' | 'xml' | 'html' | 'srt' | 'vtt' | 'code'

export const TEXT_EXTENSIONS: Readonly<Record<TextFormat, readonly string[]>> = {
  markdown: ['md', 'markdown', 'mdown', 'mkd', 'mkdn', 'mdx'],
  plain: ['txt', 'text', 'log', 'nfo'],
  rst: ['rst', 'rest'],
  org: ['org'],
  asciidoc: ['adoc', 'asciidoc'],
  latex: ['tex', 'latex', 'ltx'],
  csv: ['csv'],
  tsv: ['tsv'],
  json: ['json', 'jsonc', 'json5', 'jsonl', 'ndjson'],
  yaml: ['yaml', 'yml'],
  toml: ['toml'],
  xml: ['xml'],
  html: ['html', 'htm', 'xhtml'],
  srt: ['srt'],
  vtt: ['vtt'],
  code: ['css', 'js', 'mjs', 'cjs', 'ts', 'tsx', 'jsx', 'py', 'rs', 'go', 'c', 'h',
    'cc', 'cpp', 'hpp', 'java', 'kt', 'swift', 'sh', 'bash', 'zsh', 'fish', 'sql',
    'graphql', 'gql', 'ini', 'cfg', 'conf', 'env', 'properties']
}

export const TEXT_DEFAULT_EXTENSIONS: Readonly<Record<TextFormat, string>> = {
  markdown: 'md', plain: 'txt', rst: 'rst', org: 'org', asciidoc: 'adoc', latex: 'tex',
  csv: 'csv', tsv: 'tsv', json: 'json', yaml: 'yaml', toml: 'toml', xml: 'xml',
  html: 'html', srt: 'srt', vtt: 'vtt', code: 'txt'
}
