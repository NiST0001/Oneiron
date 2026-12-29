import type { BotCollection } from '../../../main/bots/collection'
import type { BotGroups } from '../../../main/bots/groups'
import { groupRelations } from '../../../main/bots/groups/relations'
import type { GroupRequest } from '../../../shared/desktop-protocol/bot-groups'

export async function executeGroupRequest(bots: BotCollection, groups: BotGroups, request: GroupRequest, current: () => void) {
  if (request.operation === 'group.save') {
    const { group: form } = request.args
    const directory = form.members.length ? await bots.list() : []
    current()
    const group = groups.save(form, directory)
    return { groups: groups.list(), ...groups.read(group.id, 0, undefined, false) }
  }
  const { operation } = request
  const { groupId: id, after, before, details } = request.args
  let notice: string | undefined
  switch (operation) {
    case 'group.delete': {
      const warning = await groups.remove(id)
      return { groups: groups.list(), warning }
    }
    case 'group.relations': return { relations: await groupRelations(bots, groups.room(id)) }
    case 'group.seen':
      groups.seen(id, request.args.after)
      return { activity: groups.activity(id) }
    case 'group.read': break
    case 'group.stop': groups.stop(id); break
    case 'group.retry': groups.retry(id, request.args.seq); break
    case 'group.yolo':
      groups.setYolo(id, request.args.enabled === true && request.args.confirmed === true)
      break
    case 'group.mode': groups.mode(id, request.args.mode); break
    case 'group.send': {
      const { paths, text, quote } = request.args
      notice = await groups.send(id, text, paths, quote, current, request.args.queue === true)
      break
    }
    default: operation satisfies never
  }
  return { ...groups.read(id, after, before, request.args.usagePage ?? !!details), after, before, ...(notice && { problem: notice }) }
}
