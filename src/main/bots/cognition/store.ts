import type { Client } from 'pg'
import { mindOf, type Bot, type BotOperation, type WorkerRecord } from '../../../shared/bots'
import { transaction, type PostgresRuntime } from '../../postgres/runtime'
import { changeMind, project, snapshot } from './personality-store'
import { observe, peopleContext, peoplePage, peopleRelations, userAccounts } from './social-store'
import type { MindEdit } from '../evolution/personality'

export interface CognitionPage { offset?: number; filter?: string; since?: number; person?: string }
type Operation = Extract<BotOperation, { action: 'workers' | 'worker.save' | 'user.accounts' | 'cognition' | 'learn' | 'people' | 'relationship.history' }>
type Profile = Pick<Bot, 'name' | 'settings'>
const owner = (bot: Profile) => ({ name: bot.name, userName: bot.settings.userName })

export async function cognitionContext(db: Client, bot: Profile, query: string, memoryIds?: string[], withAccounts = false) {
  const mind = mindOf(bot.settings)
  return { ...(withAccounts && { accounts: await userAccounts(db) }), ...await project(db, mind, query, memoryIds), ...await peopleContext(db, owner(bot), mind, query) }
}

// The existing per-bot queue owns writes. Readers see one revision across all SELECTs.
export class CognitionStore {
  constructor(private readonly pg: PostgresRuntime) {}
  private read<T>(load: (db: Client) => Promise<T>) {
    return this.pg.use('oneiron_cognition', db => transaction(db, async () => {
      await db.query('SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY')
      return load(db)
    }))
  }
  edit(bot: Bot, op: MindEdit) {
    return this.pg.use('oneiron_cognition', db => transaction(db, () => changeMind(db, op, mindOf(bot.settings))))
  }
  execute(bot: Bot, op: Operation) {
    switch (op.action) {
      case 'workers': return this.pg.use('oneiron_cognition', async db => Object.fromEntries((await db.query(
        `SELECT session,worker FROM oneiron_cognition_memory.workers WHERE worker->>'ended' IS DISTINCT FROM 'true' ORDER BY ordinal`
      )).rows.map(r => [r.session,r.worker])))
      case 'worker.save': return this.pg.use('oneiron_cognition', async db => {
        await db.query(`INSERT INTO oneiron_cognition_memory.workers(session,worker) VALUES($1,$2)
          ON CONFLICT(session) DO UPDATE SET worker=excluded.worker`, [op.session,op.worker])
        return null
      })
      case 'relationship.history': {
        const mind = mindOf(bot.settings)
        if (!mind.people) throw new Error('人物认知已关闭')
        return this.read(db => peoplePage(db, owner(bot), op.person, op.offset, mind.network))
      }
      case 'user.accounts': return this.pg.use('oneiron_cognition', db => userAccounts(db, op.accounts))
      case 'cognition': return this.read(db => cognitionContext(db, bot, op.query, op.memoryIds, op.withAccounts))
      case 'learn': return this.pg.use('oneiron_cognition', db => transaction(db, () => changeMind(db,op,mindOf(bot.settings))))
      case 'people': return this.pg.use('oneiron_cognition', db => transaction(db, () => observe(db,owner(bot),mindOf(bot.settings),op)))
    }
  }
  relations(ids: string[], network: boolean) {
    return this.read(db => peopleRelations(db, ids, network))
  }
  status(bot: Bot, page?: CognitionPage) {
    return this.read(async db => {
      const accounts = await userAccounts(db)
      if (page?.person !== undefined) return { accounts, directory: await peoplePage(db,owner(bot),page.person,page.offset), workers: [] }
      if (page) return { accounts, personality: await snapshot(db,page.offset,page.filter,page.since), workers: [] }
      const { rows: workers } = await db.query<{ session: string; worker: Omit<WorkerRecord,'path'> }>(
        `SELECT session,worker-'path' AS worker FROM oneiron_cognition_memory.workers ORDER BY ordinal`)
      return { accounts, workers }
    })
  }
}
