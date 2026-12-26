import { stat } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import type { OpenProject, Sequence } from '../../../shared/creation'
import { liveAudioPlan } from '../render/audio'
import { decode, type Features, type Recipe } from './features'

function source(open: OpenProject, sequence: Sequence, id: unknown): Recipe {
  if (id == null) {
    const audio = liveAudioPlan(open, sequence)
    if (!audio) throw new Error('时间线没有可听音轨')
    return audio
  }
  const asset = open.project.assets.find(a => a.id === id)
  if (!asset || (asset.kind !== 'audio' && asset.kind !== 'video')) throw new Error('请选择工程音频或有声视频')
  return { sources: [resolve(dirname(open.entry.file), asset.path)], graph: '[0:a:0]anull' }
}

async function stamps(files: string[]) {
  return JSON.stringify(await Promise.all(files.map(async file => {
    const { dev, ino, size, mtimeNs, ctimeNs } = await stat(file, { bigint: true })
    return `${dev}:${ino}:${size}:${mtimeNs}:${ctimeNs}`
  })))
}

// Only completed features count toward the LRU. In-flight decodes stay shared until exit.
const pending = new Map<string, Promise<Features>>()
const recent = new Map<string, Features>()
let bytes = 0
const budget = 32 * 1024 * 1024
const size = (key: string, features: Features) => key.length * 2 + features.count * 2 * Float32Array.BYTES_PER_ELEMENT

export async function features(open: OpenProject, sequence: Sequence, id: unknown) {
  const plan = source(open, sequence, id)
  const rate = sequence.sampleRate
  const before = await stamps(plan.sources)
  const key = JSON.stringify([open.entry.file, plan, rate, before])
  const hit = recent.get(key)
  if (hit) {
    recent.delete(key)
    recent.set(key, hit)
    return hit
  }
  const active = pending.get(key)
  if (active) return active
  const task = decode(dirname(open.entry.file), plan, rate).then(async result => {
    if (await stamps(plan.sources) !== before) throw new Error('音频分析期间原件已变化，请重新分析')
    const cost = size(key, result)
    if (cost <= budget) {
      recent.set(key, result)
      bytes += cost
      for (const [old, value] of recent) {
        if (bytes <= budget) break
        recent.delete(old)
        bytes -= size(old, value)
      }
    }
    return result
  }).finally(() => pending.delete(key))
  pending.set(key, task)
  return task
}
