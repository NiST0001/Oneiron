import { defineTool } from '@earendil-works/pi-coding-agent'
import { Type } from 'typebox'
import type { BotChannel, Mind, PeopleUpdate } from '../../../shared/bots'
import { ONEIRON_TOOLS } from '../../../shared/capabilities'
import { historyPageSize, profileText, type RelationshipReceipt } from '../thinking/people'
import type { cognitionContext } from '../cognition/store'

const optional = Type.Optional(Type.String())
const person = Type.Object({
  id: Type.String(), name: optional, aliases: Type.Optional(Type.Array(Type.String())),
  identity: optional, impression: optional, expectation: optional, met: Type.Optional(Type.Boolean()), event: optional
})
const link = Type.Object({
  from: Type.String(), to: Type.String(), label: Type.String(),
  status: Type.Union([Type.Literal('proposed'), Type.Literal('reported'), Type.Literal('confirmed'), Type.Literal('ended')]),
  familiarity: optional, trust: optional, feeling: optional, event: optional
})

export const relationshipGuidance = `可用 ${ONEIRON_TOOLS.relationship} 查人物、回顾经历，按完整编号更新已有档案。改名填 name，旧称自动保留为别名。确认回执后再报告结果。`

export type { RelationshipReceipt } from '../thinking/people'

// Later tool updates win over earlier proposals for the same person or direction.
export function remainingProposals(pending: PeopleUpdate | undefined, saved: RelationshipReceipt) {
  if (!pending) return
  const people = pending.people?.filter(person => !saved.people.includes(profileText(person.id)))
  const links = pending.links?.filter(link => {
    const from = profileText(link.from), to = profileText(link.to)
    return !saved.links.some(([a, b]) => a === from && b === to)
  })
  return people?.length || links?.length ? { people, links } : undefined
}

export function relationshipTool(call: BotChannel, mind: () => Mind,
  save: (id: string, patch: PeopleUpdate) => Promise<RelationshipReceipt>) {
  const name = ONEIRON_TOOLS.relationship
  return defineTool({
    name, label: '人物与关系',
    prepareLoadout: () => mind().people ? {} : { hiddenDeclarations: [name] },
    description: `lookup: 按 query 姓名、别名或编号查人物和有向关系。history: personId 的经历及历次关系快照，每页${historyPageSize}条，offset 从0开始。update: 立即保存 people 和 links 的变化，返回实际保存的档案、关系和跳过原因。改名用原 id 与 name，可将已有别名提升为主称呼。self 和 user 的档案称呼独立于软件配置。self 为自己，user 为本机用户，已有编号照用，新人物给临时 id 和姓名。同一批可引用临时 id。用 event 写经历和依据。关系按方向分别记意向 proposed、转述 reported、确认 confirmed、结束 ended。已有档案可跨聊天按完整编号修改。普通外部账号仅可用 update 修改已有档案。`,
    parameters: Type.Object({
      operation: Type.Union([Type.Literal('lookup'), Type.Literal('history'), Type.Literal('update')]),
      query: optional, personId: optional, offset: Type.Optional(Type.Integer({ minimum: 0 })),
      people: Type.Optional(Type.Array(person)), links: Type.Optional(Type.Array(link))
    }),
    async execute(id, { operation, query = '', personId = '', offset = 0, people, links }, signal) {
      signal?.throwIfAborted()
      const settings = mind()
      if (!settings.people) throw new Error('人物认知已关闭')
      let text: string, partial = false
      if (operation === 'update') {
        if (links?.length && !settings.network) throw new Error('社会关系网络已关闭')
        if (!people?.length && !links?.length) throw new Error('请提供人物或关系变化')
        const saved = await save(id, { people, links })
        const requested = { people: people?.length ?? 0, links: links?.length ?? 0 }
        const count = saved.people.length + saved.links.length
        const status = !count ? 'failed' : count < requested.people + requested.links ? 'partial' : 'saved'
        partial = status === 'partial'
        text = JSON.stringify({ status, saved, requested })
        if (!count) throw new Error('未保存任何人物或关系：' + text)
      } else if (operation === 'history') {
        text = JSON.stringify(await call({ action: 'relationship.history', person: personId, offset }))
      } else {
        const result = await call({ action: 'cognition', query }) as Awaited<ReturnType<typeof cognitionContext>>
        text = JSON.stringify(result.contacts ?? {})
      }
      return { content: [{ type: 'text' as const, text }], details: partial ? { partial } : {} }
    }
  })
}
