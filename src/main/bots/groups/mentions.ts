import type { GroupMember } from '../groups'

// Group-local handles stay stable across profile renames. Prefer the longest exact name.
export function mentions(text: string, members: GroupMember[]) {
  return parseMentions(text, members).targets
}

export function parseMentions(text: string, members: GroupMember[]) {
  text = text.replaceAll('＠', '@')
  let directed = false
  let adjacent = -1
  const word = /^[\p{L}\p{M}\p{N}\p{Emoji}\p{Emoji_Component}_]/u
  const targets = new Set<GroupMember>()
  const sorted = [...members].sort((a, b) => b.name.length - a.name.length)
  for (let i = text.indexOf('@'); i >= 0; i = text.indexOf('@', i + 1)) {
    if (i && i !== adjacent && /[\w@]/.test(text[i-1]!)) continue
    // A longer name or a missing numbered handle must never select its prefix.
    const tail = text.slice(i + 1)
    const matches = (name: string) => tail.startsWith(name) && !word.test(tail.slice(name.length))
    const member = sorted.find(m => matches(m.name))
    if (member) {
      targets.add(member)
      i += member.name.length
      adjacent = i + 1
    } else if (matches('everyone') || matches('全体')) {
      for (const m of members) targets.add(m)
      break
    } else if (word.test(tail)) directed = true
  }
  return { targets: [...targets], directed: directed || targets.size > 0 }
}
