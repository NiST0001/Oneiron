import type { GroupMember } from '../groups'

// Group-local handles stay stable across profile renames. Prefer the longest exact name.
export function mentions(text: string, members: GroupMember[]) {
  const targets = new Set<GroupMember>()
  const sorted = [...members].sort((a, b) => b.name.length - a.name.length)
  for (let i = text.indexOf('@'); i >= 0; i = text.indexOf('@', i + 1)) {
    if (i && /[\w@]/.test(text[i-1]!)) continue
    const matches = (name: string) => text.startsWith(name, i + 1) && !/\w/.test(text[i + 1 + name.length] ?? '')
    const member = sorted.find(m => matches(m.name))
    if (member) { targets.add(member); i += member.name.length }
    else if (matches('everyone') || matches('全体')) return members
  }
  return [...targets]
}
