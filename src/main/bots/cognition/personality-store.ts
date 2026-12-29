import type { Client } from 'pg'
import type { Dimension, Mind } from '../../../shared/bots'
import { dimensions, evolve, halfLife, manual, visible, type Change, type Feature, type Learn, type MindEdit } from '../evolution/personality'

async function revision(db: Client, lock = false): Promise<number> {
  return (await db.query(`SELECT revision::float8 FROM personality.state ${lock ? 'FOR UPDATE' : ''}`)).rows[0].revision
}

// Rank by the indexed evidence of semantic recalls, including consolidated aliases.
export async function project(db: Client, mind: Mind, _query: string, memoryIds: string[] = []) {
  const now = Date.now()
  const { rows } = await db.query<{ item: Feature }>(`WITH ranked AS (
    SELECT kind, item, row_number() OVER (
      PARTITION BY CASE WHEN kind IN ('relationship','preference') THEN 'social' WHEN kind='strategy' THEN 'strategy' ELSE 'character' END
      ORDER BY EXISTS (SELECT 1 FROM personality.evidence e WHERE e.feature=features.id AND e.fact=ANY($1::text[])) DESC,
        (item->>'confidence')::float8 * CASE WHEN (item->>'locked')::boolean THEN 1 ELSE
          power(0.5::float8, greatest(0,$2::float8-(item->>'updated')::float8)/$4::float8) END DESC, ordinal) AS rank
    FROM personality.features WHERE kind=ANY($3::text[])) SELECT item FROM ranked WHERE rank<=12 ORDER BY rank`,
  [memoryIds, now, dimensions.filter(k => mind[k]), halfLife])
  const select = (...kinds: Dimension[]) => rows.filter(r => kinds.includes(r.item.kind)).map(r => {
    const { kind, name, summary, context, left, right, value, confidence, stability } = visible(r.item, now)
    return { kind, name, summary, context, left, right, value, confidence, stability }
  })
  return { revision: await revision(db), social: select('relationship', 'preference'),
    character: select('growth', 'values', 'awareness'), strategy: select('strategy') }
}

// Count cited memories, not the merge aliases kept in personality.evidence.
async function growthScores(db: Client, traits: Feature[]) {
  const { rows } = await db.query<{ kind: Dimension; memories: number }>(`
    SELECT f.kind, count(DISTINCT c.fact)::float8 AS memories
    FROM personality.features f JOIN personality.history h ON h.feature=f.id
    JOIN personality.citations c ON c.change_id=h.id GROUP BY f.kind`)
  return Object.fromEntries(rows.map(({ kind, memories }) => {
    const group = traits.filter(t => t.kind === kind)
    const n = group.length
    const quality = group.reduce((sum, t) => sum + 0.6 * t.confidence + 0.4 * t.stability, 0) / n
    // Three traits and eight distinct memories give half coverage.
    const coverage = Math.sqrt(n / (n + 3) * memories / (memories + 8))
    return [kind, quality * coverage]
  }))
}

export async function snapshot(db: Client, offset = 0, filter = '', since = 0) {
  const now = Date.now()
  const traits = (await db.query<{item: Feature}>('SELECT item FROM personality.features ORDER BY ordinal')).rows
    .map(t => visible(t.item, now))
  const where = `at >= $1 ${filter ? 'AND feature=$2' : ''}`
  const args = filter ? [since, filter] : [since]
  const total: number = (await db.query(`SELECT count(*)::float8 AS total FROM personality.history WHERE ${where}`, args)).rows[0].total
  const { rows: history } = await db.query<Change & { id: string }>(`SELECT h.id::text, h.at::float8, h.reason, h.prior AS before, h.result AS after,
    coalesce((SELECT jsonb_agg(jsonb_build_object('id',s.fact,'revision',s.revision,'content',s.content) ORDER BY s.fact)
      FROM personality.citations c JOIN personality.sources s USING(fact,revision) WHERE c.change_id=h.id),'[]') AS sources
    FROM (SELECT * FROM personality.history WHERE ${where} ORDER BY at DESC,id DESC LIMIT 12 OFFSET $${args.length + 1}) h
    ORDER BY h.at DESC,h.id DESC`, [...args, offset])
  return { revision: await revision(db), traits, growthScores: await growthScores(db, traits), offset, total, history }
}

async function record(db: Client, change: Change) {
  const { before, after, at, reason, sources } = change
  const feature = (after ?? before!).id
  if (after) await db.query(`INSERT INTO personality.features(id,kind,name,context,item) VALUES($1,$2,$3,$4,$5)
    ON CONFLICT(id) DO UPDATE SET item=excluded.item`, [feature, after.kind, after.name, after.context, after])
  else await db.query('DELETE FROM personality.features WHERE id=$1', [feature])
  const { rows: [entry] } = await db.query(`INSERT INTO personality.history(feature,at,reason,prior,result)
    VALUES($1,$2,$3,$4,$5) RETURNING id`, [feature, at, reason, before, after])
  for (const s of sources) {
    await db.query('INSERT INTO personality.sources VALUES($1,$2,$3) ON CONFLICT DO NOTHING', [s.id,s.revision,s.content])
    await db.query('INSERT INTO personality.citations VALUES($1,$2,$3)', [entry.id,s.id,s.revision])
  }
}

async function learn(db: Client, op: Learn, mind: Mind) {
  const at = Date.now(), updated = new Set<string>()
  let changed = false
  for (const group of op.merged) {
    const added = await db.query(`INSERT INTO personality.evidence
      SELECT DISTINCT feature, unnest($1::text[]) FROM personality.evidence WHERE fact=ANY($1::text[]) ON CONFLICT DO NOTHING`, [group])
    changed ||= !!added.rowCount
  }
  for (const p of op.insights) {
    if (!dimensions.includes(p?.kind) || !mind[p.kind] || !p.name?.trim() || !p.summary?.trim() || !Array.isArray(p.sourceIds)) continue
    const prior = (await db.query<{item: Feature}>(`SELECT item FROM personality.features WHERE kind=$1 AND name=$2 AND context=$3`,
      [p.kind,p.name.trim(),p.context?.trim() ?? ''])).rows[0]?.item
    if (prior && (prior.locked || updated.has(prior.id))) continue
    const ids = p.sourceIds.map(id => op.merged.find(group => group.includes(id))?.[0] ?? id)
    const used = prior ? (await db.query('SELECT fact FROM personality.evidence WHERE feature=$1 AND fact=ANY($2::text[])',
      [prior.id,ids])).rows.map(row => row.fact) : []
    const sources = op.facts.filter(f => ids.includes(f.id) && !used.includes(f.id))
    const next = evolve(prior, p, sources, at)
    if (!next) continue
    await record(db, { at, before: prior, after: next, reason: p.reason || '自发思维', sources })
    await db.query('INSERT INTO personality.evidence SELECT $1, unnest($2::text[]) ON CONFLICT DO NOTHING',
      [next.id,sources.flatMap(s => op.merged.find(group => group.includes(s.id)) ?? [s.id])])
    updated.add(next.id)
  }
  return changed || updated.size > 0
}

// Caller holds one transaction for revision, evidence, current rows and history.
export async function changeMind(db: Client, op: Learn | MindEdit, mind: Mind) {
  if (op.revision !== await revision(db, true)) {
    if ('action' in op) return
    throw new Error('人格已更新，请刷新后再操作')
  }
  if ('action' in op) {
    if (!await learn(db, op, mind)) return
  } else {
    const { rows } = await db.query<{item: Feature}>('SELECT item FROM personality.features' +
      (op.edit === 'clear' ? '' : ' WHERE id=$1'), op.edit === 'clear' ? [] : [op.id])
    if (!rows.length) return
    for (const { item } of rows) await record(db, manual(item, op, Date.now()))
  }
  await db.query('UPDATE personality.state SET revision=revision+1')
}
