interface Deadline { at: number; priority?: number }

export function compareDeadline(a: Deadline, b: Deadline): number {
  return (b.priority ?? 0) - (a.priority ?? 0) || a.at - b.at
}

export function isDue(at: number, now: number): boolean {
  return at <= now
}
