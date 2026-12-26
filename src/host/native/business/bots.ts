import { checkWakeHours, wakeDefaults } from '../../../main/bots/wakeup'
import { BotGroups, type Group, type GroupRunner } from '../../../main/bots/groups'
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
  group: Group; groupId: string; mode: Group['mode']; after?: number; before?: number; text: string
  change: MindEdit; page?: CognitionPage
  avatarPng?: number[] | null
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
  stopSession?: (sessionPath: string) => Promise<void>, groupRunner?: GroupRunner): NativeBusinessDomain {
  const groups = groupRunner && new BotGroups(bots.root, id => bots.open(id), groupRunner)
  return {
    retire: () => groups?.retire(),
    shutdown: async () => groups?.shutdown(),
    domain: 'bots', operations: ['group.read', 'group.save', 'group.mode', 'group.send', 'group.stop', 'group.delete',
      'list', 'banks', 'local', 'plugins', 'projects', 'read', 'create', 'save', 'copy', 'archive', 'delete', 'open', 'status', 'mind.edit', 'memory', 'detail', 'remember', 'update', 'forget'],
    async execute(operation, args, context) {
      const input = args as Input
      try {
        if (operation.startsWith('group.')) {
          if (!groups) throw new Error('群聊服务未启用')
          const { groupId: id, after, before } = input
          if (operation === 'group.save') {
            const directory = input.group.members.length ? await bots.list() : []
            context.assertCurrent()
            const group = groups.save(input.group, directory)
            return { groups: groups.list(), ...groups.read(group.id) }
          }
          if (operation === 'group.delete') {
            groups.remove(id)
            return { groups: groups.list() }
          }
          if (operation === 'group.mode') groups.mode(id, input.mode)
          if (operation === 'group.send') groups.send(id, input.text)
          if (operation === 'group.stop') groups.stop(id)
          return { ...groups.read(id, after, before), after, before }
        }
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
          return { items: await bots.list(), groups: groups?.list(), ...catalog, defaultDirectory: bots.root, draft: { name: '', description: '', instructions: '',
            tools: ['read', 'grep', 'find', 'ls'], model: null, wakeup: wakeDefaults, settings: botSettings('direct'), maintenance: dailyDefault, autoSoul: false, rule: '', soul: '', embedding: null } }
        }
        if (operation === 'open') {
          const { cwd, sessionId, sessionPath, name } = await bots.open(input.botId)
          return { cwd, sessionId, sessionPath, name }
        }
        if (operation === 'create' || operation === 'save') {
          const draft = { ...input.draft, name: input.draft.name.trim() }
          if (!draft.name || !draft.model?.id) throw new Error('请填写名称并选择模型')
          if (input.avatarPng !== undefined) draft.avatar = input.avatarPng === null ? null : Buffer.from(input.avatarPng).toString('base64')
          if (draft.wakeup) checkWakeHours(draft.wakeup)
          const embedding = draft.embedding
          if (embedding?.provider) draft.embedding = providerEmbedding(embedding.provider, embedding.identifier, embedding.dimensions)
          const repo = operation === 'save' ? await bots.get(input.botId) : undefined
          const previous = (await repo?.read())?.settings.disabledCapabilities ?? []
          const bot = repo ? await repo.save(draft) : await bots.create(draft, input.directory)
          if (draft.wakeup) bot.wakeup = await bots.schedule(bot.botId).update(draft.wakeup.edit, draft.wakeup)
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
        if (operation === 'read') return { bot: { ...await repo.read(), wakeup: await bots.schedule(input.botId).read() } }
        if (operation === 'archive') {
          const bot = await repo.archive(input.archived)
          bots.schedule(input.botId).activate(!input.archived)
          const response = { bot, items: await bots.list() }
          changed?.()
          return response
        }
        if (operation === 'copy') {
          const bot = await repo.read()
          delete bot.settings.reflection
          bot.maintenance = dailyDefault
          bot.autoSoul = false
          bot.pluginIds = await repo.plugins()
          bot.avatar = await repo.avatar()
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
