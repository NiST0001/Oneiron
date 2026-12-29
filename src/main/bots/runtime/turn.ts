import type { Fact, PeopleUpdate } from '../../../shared/bots'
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
  readonly privatePsyche: (Psyche | undefined)[] = []
  readonly plans: string[] = []
  linkPeers: string[] = []
  endTurn = false
  toolsOnly = false

  memoryRequest() {
    return { tasks: this.tasks.slice(), source: this.source, memories: this.memories.slice() }
  }
}
