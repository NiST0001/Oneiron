import type { Fact, PeopleUpdate } from '../../../shared/bots'
import type { Work } from '../evolution/workload'
import type { Psyche } from '../thinking/psyche'
import type { ChannelMemory } from '../groups'

// A private turn includes steered messages. Each member action, delivery and wake starts fresh.
export class BotTurn {
  readonly memories: Fact[] = []
  readonly tasks: string[] = []
  sharedRecall?: Fact[]
  source?: ChannelMemory['source']
  contacts?: PeopleUpdate
  contact?: Psyche['contact']
  readonly earlierContacts: { update?: PeopleUpdate; linkPeers: string[] }[] = []
  readonly privateCuts: number[] = []
  readonly privatePsyche: (Psyche | undefined)[] = []
  readonly plans: string[] = []
  linkPeers: string[] = []
  endTurn = false
  toolsOnly = false

  workStarted?: number
  participation?: ChannelMemory['participation']
  effort?: Pick<Psyche, 'load' | 'interest' | 'sameInterest'>

  private waits: { start: number; end: number }[] = []

  pauseWork() {
    if (this.workStarted === undefined) return
    const wait = { start: Date.now(), end: Infinity }
    this.waits.push(wait)
    return () => { wait.end = Date.now() }
  }

  takeWork(tools = false, end = Date.now()): Work | undefined {
    const start = this.workStarted, waits = this.waits
    this.workStarted = undefined
    this.waits = []
    if (start !== undefined) return { start, end, tools, ...(waits.length && { waits }) }
  }

  memoryRequest() {
    return { tasks: this.tasks.slice(), source: this.source, memories: this.memories.slice() }
  }
}
