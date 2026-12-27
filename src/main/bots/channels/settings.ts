import type { ChannelSettings } from '../../../shared/desktop-protocol/bot-channels'
import type { Account } from './adapter'

type Preferences = Pick<Account, 'groupMode' | 'settings' | 'rooms'>
const defaults: ChannelSettings = {
  mode: 'mention', limit: 100, minutes: 30, tokens: 8192, mergeSeconds: 3, maxSeconds: 10,
  cooldownSeconds: 0, images: true, audio: true, proactiveRead: true
}

export function groupSettings(account: Preferences, room?: string): ChannelSettings {
  return { ...defaults, mode: account.groupMode ?? defaults.mode, ...account.settings,
    ...(room ? account.rooms?.[room] : undefined) }
}

function differences(value: ChannelSettings, base: ChannelSettings): Partial<ChannelSettings> {
  return Object.fromEntries(Object.entries(value).filter(([key, field]) => field !== base[key as keyof ChannelSettings]))
}

function validate(value: ChannelSettings) {
  if (!['off', 'mention', 'read', 'auto', 'silent'].includes(value.mode)) throw new Error('请选择群消息接收方式')
  if (![value.limit, value.minutes, value.tokens].every(n => Number.isSafeInteger(n) && n > 0)) {
    throw new Error('消息条数、分钟数和 Token 预算请填写正整数')
  }
  if (![value.mergeSeconds, value.maxSeconds, value.cooldownSeconds].every(n => Number.isSafeInteger(n) && n >= 0)) {
    throw new Error('合并等待、最长等待和冷却时间请填写非负整数秒')
  }
  if (value.maxSeconds < value.mergeSeconds) throw new Error('最长等待时间应大于或等于合并等待时间')
  if (![value.images, value.audio, value.proactiveRead].every(v => typeof v === 'boolean')) throw new Error('群消息开关值无效')
}

export function editSettings<T extends Preferences>(account: T, room: string, settings: Partial<ChannelSettings> | null): T {
  if (typeof room !== 'string' || (room && !room.trim())) throw new Error('请填写群号或群 OpenID')
  room = room.trim()
  if (settings !== null && (!settings || typeof settings !== 'object' || Array.isArray(settings) ||
    Object.keys(settings).some(key => !Object.hasOwn(defaults, key)))) throw new Error('群消息设置无效')
  const next = { ...account }
  const rooms = room && settings ? { ...account.rooms, [room]: { ...account.rooms?.[room], ...settings } } : { ...account.rooms }
  if (room === '') {
    const base = settings === null ? defaults : { ...groupSettings(account), ...settings }
    validate(base)
    // Binding and reconnect still use groupMode as the account's source of truth.
    next.groupMode = base.mode
    const overrides = differences(base, defaults)
    delete overrides.mode
    if (Object.keys(overrides).length) next.settings = overrides
    else delete next.settings
  } else if (settings === null) delete rooms[room]
  const base = groupSettings(next)
  for (const id of room ? [room] : Object.keys(rooms)) {
    const value = { ...base, ...rooms[id] }
    if (!room && value.maxSeconds < value.mergeSeconds) {
      // A new account default can cross the other, room-specific timer.
      if (rooms[id].maxSeconds === undefined) value.maxSeconds = value.mergeSeconds
      else value.mergeSeconds = value.maxSeconds
    }
    validate(value)
    const overrides = differences(value, base)
    if (Object.keys(overrides).length) rooms[id] = overrides
    else delete rooms[id]
  }
  if (Object.keys(rooms).length) next.rooms = rooms
  else delete next.rooms
  return next
}
