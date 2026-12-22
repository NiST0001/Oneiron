import type { BotCollection } from '../../../main/bots/collection'
import type { ProviderVisibilityStore } from '../../../main/provider-visibility'
import type { MemoryInput } from '../../../main/memory/bot-memory'
import { providerEmbedding } from '../../../main/memory/embeddings'
import { botSettings, dailyDefault, type BotDraft, type BotModel } from '../../../shared/bots'
import type { CapabilityItem } from '../../../shared/capability-settings'
import { botPlugins } from '../../../main/bots/plugins'
import { chatPort, localModels, localProvider } from '../../../main/bots/local-models'
import type { NativeBusinessDomain } from './types'

import type { CognitionPage } from '../../../main/bots/cognition/store'
import type { MindEdit } from '../../../main/bots/cognition/personality'

interface Input extends MemoryInput {
  change: MindEdit; page?: CognitionPage
  port?: number; botId: string; draft: BotDraft; directory?: string; archived: boolean
}

export function createBotsDomain(bots: BotCollection, visibility: Pick<ProviderVisibilityStore, 'filterModels'>,
  models: () => Promise<BotModel[]>, extensions: () => Promise<string[]>,
  listProjects: (current: () => void) => Promise<{ cwd: string; title: string }[]>,
  capabilities?: {
    list(cwd: string | undefined, current: () => void): Promise<CapabilityItem[]>
    changed(path: string): void
  },
  changed?: () => void,
  stopSession?: (sessionPath: string) => Promise<void>): NativeBusinessDomain {
  return {
    domain: 'bots', operations: ['list', 'banks', 'local', 'plugins', 'projects', 'read', 'create', 'save', 'copy', 'archive', 'delete', 'open', 'status', 'mind.edit', 'memory', 'detail', 'remember', 'update', 'forget'],
    async execute(operation, args, context) {
      const input = args as Input
      try {
        if (operation === 'projects') return { items: await listProjects(context.assertCurrent) }
        if (operation === 'plugins') {
          const items = botPlugins(await extensions()).map(({ id, name }) => ({ id, name }))
          const repo = input.botId ? await bots.get(input.botId) : undefined
          const catalogue = await capabilities?.list(repo?.paths.files, context.assertCurrent)
          return { items, pluginIds: await repo?.plugins() ?? [], capabilities: catalogue }
        }
        if (operation === 'local') {
          const port = input.port ?? chatPort
          const { chat, embeddings } = await localModels(port)
          if (port !== chatPort) return { chatProvider: null, models: [], embeddings }
          const choices = await visibility.filterModels(chat.map(({ id }) => ({ provider: localProvider, id })))
          return { chatProvider: localProvider, chatHidden: chat.length > 0 && !choices.length, models: choices, embeddings }
        }
        if (operation === 'banks') return { items: await bots.list() }
        if (operation === 'list') {
          // Runtime snapshots can still contain unloaded LM Studio instances.
          // Only the live local directory supplies that provider's choices.
          const catalog = await models().then(rows => visibility.filterModels(rows.filter(m => m.provider !== localProvider)))
            .then(models => ({ models }), error => ({ modelError: error instanceof Error ? error.message : '模型目录读取失败' }))
          return { items: await bots.list(), ...catalog, defaultDirectory: bots.root, draft: { name: '', description: '', instructions: '',
            tools: ['read', 'grep', 'find', 'ls'], model: null, settings: botSettings('direct'), maintenance: dailyDefault, autoSoul: false, rule: '', soul: '', embedding: null } }
        }
        if (operation === 'open') {
          const { cwd, sessionId, sessionPath, name } = await bots.open(input.botId)
          return { cwd, sessionId, sessionPath, name }
        }
        if (operation === 'create' || operation === 'save') {
          const draft = { ...input.draft, name: input.draft.name.trim() }
          if (!draft.name || !draft.model?.id) throw new Error('请填写名称并选择模型')
          const embedding = draft.embedding
          if (embedding?.provider) draft.embedding = providerEmbedding(embedding.provider, embedding.identifier, embedding.dimensions)
          const repo = operation === 'save' ? await bots.get(input.botId) : undefined
          const previous = (await repo?.read())?.settings.disabledCapabilities ?? []
          const bot = repo ? await repo.save(draft) : await bots.create(draft, input.directory)
          if (repo && bot.sessionPath && JSON.stringify(previous) !== JSON.stringify(draft.settings.disabledCapabilities ?? [])) {
            capabilities?.changed(bot.sessionPath)
          }
          changed?.()
          return { bot, items: await bots.list() }
        }
        if (operation === 'delete') {
          await bots.remove(input.botId, stopSession)
          const response = { items: await bots.list() }
          changed?.()
          return response
        }
        const repo = await bots.get(input.botId)
        if (operation === 'mind.edit') await bots.memories(repo).editMind(input.change)
        if (operation === 'status' || operation === 'mind.edit') return await bots.status(repo, input.page)
        if (operation === 'read') return { bot: await repo.read() }
        if (operation === 'archive') {
          const bot = await repo.archive(input.archived), response = { bot, items: await bots.list() }
          changed?.()
          return response
        }
        if (operation === 'copy') {
          const bot = await repo.read()
          delete bot.settings.reflection
          bot.maintenance = dailyDefault
          bot.autoSoul = false
          bot.pluginIds = await repo.plugins()
          const response = { bot: await bots.create({ ...bot, name: bot.name + ' 副本' }), items: await bots.list() }
          changed?.()
          return response
        }
        return await bots.memories(repo).manage(operation, input)
      } catch (error) {
        return { error: error instanceof Error ? error.message : '智能体操作失败' }
      }
    }
  }
}
