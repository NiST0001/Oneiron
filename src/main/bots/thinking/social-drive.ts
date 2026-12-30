import { strengthen } from './topic'

const hour = 3_600_000
const contactWindow = 48 * hour

// Shorter encounter intervals carry more weight. A contact pause only shifts eligibility.
export function longingStrength(interval: number) {
  return 100 * contactWindow / (contactWindow + interval)
}

export function socialDrive(lastInteraction: number | undefined, now: number, longing: number) {
  const alone = lastInteraction ? Math.max(0, now - lastInteraction) : 0
  const solitude = 1 - Math.exp(-alone / contactWindow)
  return { hoursAlone: Math.floor(alone / hour), contact: strengthen(longing, solitude) / 100 }
}
