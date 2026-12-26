import { mindOf } from '../../../shared/bots'
import type { Link } from '../cognition/people'
import type { BotCollection } from '../collection'
import type { Group } from '../groups'

export async function groupRelations(bots: BotCollection, group: Group) {
  const observers = await Promise.allSettled(group.members.map(async ({ botId, name }) => {
    const repo = await bots.get(botId)
    const bot = await repo.read()
    if (bot.settings.mode !== 'cognition') return
    const mind = mindOf(bot.settings)
    if (!mind.people) return

    const cognition = bots.memories(repo).cognition
    const roster = new Map([['self', name]])
    for (const peer of group.members) if (peer.botId !== botId) roster.set(`bot:${peer.botId}`, peer.name)
    const rows = await cognition.relations([...roster.keys()], mind.network)
    const byId = new Map(rows.map(row => [row.id, row]))
    const people = [], links: Omit<Link, 'event'>[] = []
    for (const [id, handle] of roster) {
      const person = byId.get(id)
      if (!person) continue
      people.push({ id, name: handle, impression: person.impression ?? '' })
      if (!mind.network || !person.links) continue
      for (const { from, to, label, status, familiarity, trust, feeling } of person.links) {
        if (from === id && roster.has(to)) links.push({ from, to, label, status, familiarity, trust, feeling })
      }
    }
    return { botId, name, people: { people, links } }
  }))
  return observers.flatMap(result => result.status === 'fulfilled' && result.value ? [result.value] : [])
}
