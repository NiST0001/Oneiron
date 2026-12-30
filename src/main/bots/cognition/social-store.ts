import type { Client } from 'pg'
import type { Mind } from '../../../shared/bots'
import { memoryPeers, observationScope } from '../thinking/identity'
import { displayName, historyPageSize, profileText as text, type Link, type Observation, type PeopleOwner,
  type Person, type PersonEvent, type RelationshipReceipt } from '../thinking/people'

// Keep account identifiers out of model-facing person profiles and relationship tools.
export async function userAccounts(db: Client, accounts?: string[]): Promise<string[] | null> {
  const { rows } = accounts
    ? await db.query("UPDATE social.people SET profile=jsonb_set(profile,'{myQQ}',$1::jsonb) WHERE id='user' RETURNING profile->'myQQ' AS ids", [JSON.stringify(accounts)])
    : await db.query("SELECT profile->'myQQ' AS ids FROM social.people WHERE id='user'")
  return rows[0].ids
}

const profile = `SELECT id,name,profile-'myQQ' AS profile,ARRAY(SELECT a.name FROM social.aliases a WHERE a.person=p.id ORDER BY a.name) aliases
  FROM social.people p`
const order = ` ORDER BY CASE id WHEN 'self' THEN 0 WHEN 'user' THEN 1 ELSE 2 END, length(id),id`
async function persons(db: Client, owner: PeopleOwner, ids: string[]): Promise<Person[]> {
  const { rows } = await db.query(profile + ' WHERE id=ANY($1)' + order, [ids])
  return rows.map(({ id, name, profile, aliases }) => ({ ...profile, id, aliases, name: displayName(owner,id,name,profile.named) }))
}
async function links(db: Client, where: string, args: unknown[]): Promise<Link[]> {
  const { rows } = await db.query(`SELECT detail FROM social.links WHERE ${where} ORDER BY ordinal`, args)
  return rows.map(r => r.detail)
}
async function events(db: Client, where: string, args: unknown[], limit: number, offset?: number): Promise<(PersonEvent & { id?: string })[]> {
  const { rows } = await db.query(`SELECT e.id::text,o.at::float8,o.source,e.src,e.dst,e.detail,e.relation FROM
    (SELECT * FROM social.events WHERE ${where} ORDER BY id DESC LIMIT $${args.length + 1} OFFSET $${args.length + 2}) e
    JOIN social.observations o ON o.id=e.observation ORDER BY e.id DESC`, [...args, limit, offset ?? 0])
  return rows.map(({ id, at, source, src, dst, detail, relation }) => ({
    ...(offset !== undefined && { id, ...(relation && { relation }) }), at, source, ids: dst ? [src,dst] : [src], text: detail
  }))
}

const withinRoster = 'src=ANY($1) AND dst=ANY($1)'

// A directory page follows either endpoint; a context only includes edges within its roster.
async function related(db: Client, network: boolean, target: string | string[], limit: number, offset?: number) {
  const roster = Array.isArray(target)
  const args = target ? [target] : []
  const where = roster ? withinRoster : target ? '(src=$1 OR dst=$1)' : 'TRUE'
  const history = roster ? 'src=ANY($1) AND (dst IS NULL OR dst=ANY($1))' : where
  const graph = network ? await links(db, where, args) : undefined
  const recent = await events(db, network ? history : `${history} AND dst IS NULL`, args, limit, offset)
  return { links: graph, events: recent }
}

export async function peoplePage(db: Client, owner: PeopleOwner, person = '', offset = 0, network = true) {
  const selected = person ? (await persons(db, owner, [person]))[0] : undefined
  const index = await db.query<{id: string; name: string; named: boolean}>("SELECT id,name,profile ? 'named' AS named FROM social.people" + order)
  const people = index.rows.map(({ id, name, named }) => selected?.id === id ? selected : { id, name: displayName(owner,id,name,named) })
  const { links: graph, events: recent } = await related(db, network, person, historyPageSize + 1, offset)
  return { people, links: graph ?? [], offset, events: recent.slice(0, historyPageSize), hasMore: recent.length > historyPageSize }
}

export async function peopleRelations(db: Client, ids: string[], network: boolean) {
  const { rows } = await db.query<{ id: string; impression: string | null; links: Link[] | null }>(`
    SELECT p.id, p.profile->>'impression' AS impression, outgoing.links
    FROM social.people p LEFT JOIN (
      SELECT src, jsonb_agg(detail ORDER BY ordinal) AS links FROM social.links
      WHERE $2 AND ${withinRoster} GROUP BY src
    ) outgoing ON outgoing.src=p.id WHERE p.id=ANY($1)`, [ids, network])
  return rows
}

export async function peopleContext(db: Client, owner: PeopleOwner, mind: Mind, query: string) {
  if (!mind.people) return {}
  const keys = [...query.split(/[\s"，、。；：,;【】\[\]{}]+/u), ...memoryPeers(query)]
  const { rows } = await db.query(`WITH mentioned AS (
    SELECT id FROM social.people WHERE id NOT IN ('self','user') AND (id=ANY($3) OR strpos(lower($1),lower(name))>0)
    UNION SELECT person FROM social.aliases WHERE person NOT IN ('self','user') AND strpos(lower($1),lower(name))>0
  ) SELECT id FROM mentioned UNION SELECT 'self' UNION SELECT 'user'
    UNION (SELECT id FROM social.people WHERE id NOT IN ('self','user') ORDER BY mentioned DESC NULLS LAST LIMIT 4)
    UNION SELECT dst FROM social.links WHERE $2 AND src IN (SELECT id FROM mentioned)
    UNION SELECT src FROM social.links WHERE $2 AND dst IN (SELECT id FROM mentioned)`, [query,mind.network,keys])
  const ids = rows.map(r => r.id)
  const people = await persons(db, owner, ids)
  return { contacts: { people, ...await related(db, mind.network, ids, 6) } }
}

// Load only the people referenced by this observation. Temporary IDs stay local to the turn.
export async function observe(db: Client, owner: PeopleOwner, mind: Mind, op: Observation, at = Date.now()) {
  const saved: RelationshipReceipt = { people: [], links: [] }
  if (!mind.people) return { ...saved, reason: '人物认知已关闭' }
  const { source, update } = op, direct = 'turn' in source
  const scope = observationScope(source)
  const evidence = 'memory' in source ? { memory: source.memory, revision: source.revision }
    : 'extraction' in source ? { extraction: source.extraction } : { turn: source.turn, peers: source.peers }
  if (!direct && source.evidenceAt != null) at = source.evidenceAt
  const canReassess = async (src: string, dst: string | null) => {
    if (direct) return true
    if (source.evidenceAt == null) return false
    const newer = await db.query(`SELECT 1 FROM social.events e JOIN social.observations o ON o.id=e.observation
      WHERE e.src=$1 AND e.dst IS NOT DISTINCT FROM $2 AND o.at >= $3 LIMIT 1`, [src, dst, source.evidenceAt])
    return !newer.rowCount
  }
  const entry = (await db.query('INSERT INTO social.observations(source,at) VALUES($1,$2) ON CONFLICT DO NOTHING RETURNING id', [evidence,at])).rows[0]
  if (!entry) return { ...saved, reason: '该来源已处理，跳过重复提交' }
  const record = (src: string, detail: string, link?: Link) => db.query(
    'INSERT INTO social.events(observation,src,dst,detail,relation) VALUES($1,$2,$3,$4,$5)', [entry.id,src,link?.to,detail,link])
  const items = Array.isArray(update.people) ? update.people : []
  const edges = mind.network && Array.isArray(update.links) ? update.links : []
  const ids = ['self','user',...items.map(p => text(p?.id)),...edges.flatMap(l => [text(l?.from),text(l?.to)])]
  const refs = new Map((await persons(db,owner,ids)).map(p => [p.id,p]))
  const created = new Set<string>()
  if (scope.localTurn) await db.query(`UPDATE social.people SET profile=profile || jsonb_build_object('lastInteraction',$1::bigint) WHERE id='user'`, [at])
  for (const item of items) {
    const id = text(item?.id), label = text(item?.name)
    const skip = (reason: string) => { if (scope.tool) (saved.skipped ??= []).push({ id, reason }) }
    if (!id) { skip('缺少人物编号'); continue }
    let p = refs.get(id)
    if (!p && (!scope.allowed(id) || (direct && source.existingOnly))) {
      skip('未找到该编号的已有档案，请核对完整编号')
      continue
    }
    const peer = scope.peers.has(id)
    if (!p && (label || peer)) {
      if (!peer && !id.startsWith('distinct:')) {
        const matches = (await db.query(`SELECT id FROM social.people WHERE lower(name)=lower($1)
          UNION SELECT person FROM social.aliases WHERE lower(name)=lower($1)`, [label])).rows.map(r => r.id)
        for (const key of ['self','user']) if (refs.get(key)?.name.toLowerCase() === label.toLowerCase() && !matches.includes(key)) matches.push(key)
        if (matches.length > 1 || (matches[0] && !scope.byName(matches[0]))) {
          skip('姓名或别名已有归属，请指定准确的人物编号')
          continue
        }
        if (matches.length) p = refs.get(matches[0]) ?? (await persons(db,owner,matches))[0]
      }
      if (!p) {
        const key = peer ? id : (await db.query("SELECT 'p'||nextval('social.person_id') AS id")).rows[0].id
        p = { id: key, name: label || id, aliases: [], met: false }
        created.add(key)
      }
      refs.set(id,p)
      refs.set(p.id,p)
    }
    if (!p) { skip('未找到档案，新建人物需要姓名'); continue }
    const previousName = p.name
    const fresh = created.has(p.id)
    const exact = id === p.id
    const current = direct || fresh || await canReassess(p.id, null)
    const alias = p.aliases.includes(label)
    if (scope.tool && !exact && alias) {
      skip('提升别名请使用原人物的完整编号')
      continue
    }
    if (current) {
      if (label && label !== p.name && (exact || !alias)) {
        if (alias) await db.query('DELETE FROM social.aliases WHERE person=$1 AND name=$2', [p.id, label])
        if (p.name !== '当前对话者' && p.name !== p.id) p.aliases.push(p.name)
        p.name = label
      }
      if (exact && label && (p.id === 'self' || p.id === 'user')) p.named = true
      const aliases = Array.isArray(item.aliases) ? item.aliases.map(text) : []
      p.aliases = [...new Set([...p.aliases, ...aliases])].filter(n => n && n !== p.name)
      if (typeof item.expectation === 'string') p.expectation = text(item.expectation)
      if (typeof item.met === 'boolean' && p.id !== 'user' && p.id !== 'self') p.met = item.met
      if (fresh && edges.some(l => l?.from === 'self' && l.to === id && l.status === 'proposed')) p.met = false
    }
    if (direct) {
      p.lastMention = at
      if (scope.interacted(p.id)) p.lastInteraction = at
    }
    const reason = current ? text(item.reassessment) : ''
    let changed = current
    for (const key of ['identity','impression'] as const) {
      if (!text(item[key]) || (!current && p[key])) continue
      p[key] = text(item[key])
      changed = true
    }
    if (!changed) continue
    const { id: key, name, aliases, ...detail } = p
    await db.query(`INSERT INTO social.people VALUES($1,$2,$3,$4) ON CONFLICT(id) DO UPDATE SET
      name=excluded.name,profile=excluded.profile ||
        CASE WHEN social.people.profile ? 'myQQ' THEN jsonb_build_object('myQQ',social.people.profile->'myQQ') ELSE '{}'::jsonb END,
      mentioned=excluded.mentioned`, [key,name,detail,p.lastMention])
    if (aliases.length) await db.query('INSERT INTO social.aliases SELECT $1,unnest($2::text[]) ON CONFLICT DO NOTHING', [key,aliases])
    saved.people.push(id)
    if (scope.tool) (saved.profiles ??= []).push({ id, personId: key,
      ...(label && { name }), ...(!fresh && previousName !== name && previousName !== key && direct && !source.existingOnly && { previousName }) })
    await record(key, reason || text(item.event) || text(item.impression) || text(item.identity) || `提到${name}`)
  }
  for (const patch of edges) {
    const from = refs.get(text(patch?.from))?.id, to = refs.get(text(patch?.to))?.id
    if (!from || !to || from === to || !scope.endpoint(from) || !scope.endpoint(to)) {
      if (scope.tool) (saved.skipped ??= []).push({ from: text(patch?.from), to: text(patch?.to),
        reason: from && from === to ? '关系两端是同一人物' : '关系端点缺失或超出本轮关系范围' })
      continue
    }
    let link = (await links(db,'src=$1 AND dst=$2',[from,to]))[0]
    if (!direct && link?.status === 'ended') continue
    let changed = false
    if ((direct || !link) && text(patch.label) && ['proposed','reported','confirmed','ended'].includes(patch.status)) {
      link = { ...link, from, to, label: text(patch.label), status: patch.status }
      changed = true
    }
    if (!link) {
      if (scope.tool) (saved.skipped ??= []).push({ from, to, reason: '新关系需要名称和有效状态' })
      continue
    }
    const reason = text(patch.reassessment) && await canReassess(from, to) ? text(patch.reassessment) : ''
    for (const key of ['familiarity','trust','feeling'] as const) {
      if (!text(patch[key]) || (!direct && link[key] && !reason)) continue
      link[key] = text(patch[key])
      changed = true
    }
    if (!direct && !changed) continue
    await db.query(`INSERT INTO social.links(src,dst,detail) VALUES($1,$2,$3)
      ON CONFLICT(src,dst) DO UPDATE SET detail=excluded.detail`, [from,to,link])
    saved.links.push([text(patch.from), text(patch.to)])
    await record(from, reason || text(patch.event) || link.label, link)
  }
  return saved
}
