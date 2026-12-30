import { BotChannels } from '../../../main/bots/channels'
import { checkWakeHours, wakeDefaults } from '../../../main/bots/autonomy/wakeup'
import { BotGroups, type GroupRunner } from '../../../main/bots/groups'
import type { GroupEvent, GroupRequest } from '../../../shared/desktop-protocol/bot-groups'
import { executeGroupRequest } from './bot-groups'
import type { BotCollection } from '../../../main/bots/collection'
import type { ProviderVisibilityStore } from '../../../main/provider-visibility'
import type { MemoryInput } from '../../../main/memory/bot-memory'
import { providerEmbedding } from '../../../main/memory/embeddings'
import { botSettings, dailyDefault, type BotDraft, type BotModel } from '../../../shared/bots'
import type { CapabilityItem } from '../../../shared/capability-settings'
import { BOT_OPERATIONS } from '../../../shared/desktop-protocol/bot-operations'
import type { ChannelSettings, GroupReception } from '../../../shared/desktop-protocol/bot-channels'
import { botPlugins } from '../../../main/bots/plugins'
import { chatPort, localModels, localProvider } from '../../../main/bots/local-models'
import type { NativeBusinessDomain } from './types'

import type { CognitionPage } from '../../../main/bots/cognition/store'
import type { MindEdit } from '../../../main/bots/evolution/personality'

interface Input extends MemoryInput {
  provider: string; appId: string; secret: string; endpoint?: string; groupMode?: GroupReception
  room: string; settings: Partial<ChannelSettings> | null
  kind: 'user' | 'group'; enabled: boolean; name: string
  change: MindEdit; page?: CognitionPage
  avatarPng?: number[] | null
  wakeOffset?: number
  resetConversationModel?: BotModel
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
  stopSession?: (sessionPath: string) => Promise<void>, groupRunner?: GroupRunner,
  progress?: (event: GroupEvent) => void, channelChanged?: (botId: string) => void,
  captureSession?: (sessionPath: string) => Promise<void>): NativeBusinessDomain {
  const groups = groupRunner && new BotGroups(bots.root, id => bots.open(id), groupRunner, progress)
  const channels = groupRunner && new BotChannels(bots.root, bots, groupRunner, undefined, undefined, channelChanged)
  void channels?.start().catch(() => console.warn('[oneiron] 智能体消息渠道读取失败'))
  bots.channels = channels
  bots.groups = groups
  const retire = () => {
    if (bots.channels === channels) bots.channels = undefined
    if (bots.groups === groups) bots.groups = undefined
    channels?.retire()
    groups?.retire()
  }
  return {
    retire,
    shutdown: async () => { retire(); await Promise.all([channels?.shutdown(), groups?.shutdown()]) },
    domain: 'bots', operations: BOT_OPERATIONS,
    async execute(operation, args, context) {
      try {
        if (operation.startsWith('group.')) {
          if (!groups) throw new Error('群聊服务未启用')
          return await executeGroupRequest(bots, groups, { operation, args } as GroupRequest, context.assertCurrent)
        }
        const input = args as Input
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
          const rooms = groups?.list()
          return { items: await bots.list(), groups: rooms, activity: rooms?.map(room => groups!.activity(room.id)), ...catalog, defaultDirectory: bots.root, draft: { name: '', description: '', instructions: '',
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
          const wakeEnabled = repo && (await bots.schedule(repo.identity.botId).read()).enabled
          const bot = repo ? await repo.save(draft) : await bots.create(draft, input.directory)
          channels?.setAccess(bot.botId, bot.settings.channelYolo === true, bot.settings.channelOwners ?? '')
          if (repo && bot.sessionPath && input.resetConversationModel) {
            await bots.resetConversationModel(bot.sessionPath, input.resetConversationModel, context.assertCurrent)
          }
          if (draft.wakeup) bot.wakeup = await bots.schedule(bot.botId).update(draft.wakeup.edit, draft.wakeup)
          if (repo && bot.sessionPath && ((draft.wakeup && draft.wakeup.enabled !== wakeEnabled) ||
            JSON.stringify(previous) !== JSON.stringify(draft.settings.disabledCapabilities ?? []))) {
            capabilities?.changed(bot.sessionPath)
          }
          changed?.()
          return { bot, items: await bots.list() }
        }
        if (operation === 'delete') {
          const warning = await bots.remove(input.botId, stopSession, captureSession, channels)
          await channels?.update(input.botId, 'delete')
          const response = { items: await bots.list(), ...(warning && { warning }) }
          changed?.()
          return response
        }
        if (operation.startsWith('channel.')) {
          if (operation !== 'channel.list') await bots.get(input.botId)
          if (!channels) throw new Error('消息渠道未启用')
          if (['channel.retry', 'channel.export', 'channel.clear'].includes(operation)) {
            return channels.history(input.botId, operation, args as import('../../../main/bots/channels').HistoryAction)
          }
          const { provider, appId, secret, kind, id, enabled, name } = input
          if (operation === 'channel.connection') {
            await channels.connection(input.botId, provider, appId, enabled, 'user')
            return { channels: await channels.update(input.botId) }
          }
          if (operation === 'channel.groupState') {
            await channels.checkGroup(input.botId, appId, input.room)
            return { channels: await channels.update(input.botId) }
          }
          const change = operation === 'channel.list' ? undefined
            : operation === 'channel.settings' ? { provider, appId, preferences: { room: input.room, settings: input.settings } }
            : operation === 'channel.alias' ? { provider, appId, alias: { kind, id, name } }
            : operation === 'channel.block' ? { provider, appId, block: { kind, id, enabled } }
            : operation === 'channel.bind' ? { provider, appId: appId ?? '', secret: secret ?? '', endpoint: input.endpoint, groupMode: input.groupMode } : { provider, appId }
          return { providers: channels.providers(), channels: await channels.update(input.botId, change) }
        }
        const repo = await bots.get(input.botId)
        if (operation === 'mind.edit') await bots.memories(repo).editMind(input.change)
        if (operation === 'status' || operation === 'mind.edit') return await bots.status(repo, input.page, input.wakeOffset)
        if (operation === 'read') {
          const bot = await repo.read()
          return { providers: channels?.providers(), channels: await channels?.update(input.botId), bot: { ...bot,
            wakeup: await bots.schedule(input.botId).read(), conversationModel: bots.conversationModel(bot.sessionPath) } }
        }
        if (operation === 'archive') {
          const bot = await repo.archive(input.archived)
          bots.schedule(input.botId).activate(!input.archived)
          await channels?.start()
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
