import type { Rhythm } from '../evolution/rhythm'
import { feelingCues, reviewFeeling } from '../evolution/feelings'
import { longingCues, reviewLonging } from '../evolution/longing'
import { habitCues, reviewHabit } from '../evolution/habits'
import { occasionCues, reviewOccasion } from '../evolution/occasions'

export type PersonalCue = 'feeling' | 'longing' | 'habit' | 'occasion'
export interface Cue {
  kind: PersonalCue | 'need' | 'event' | 'goal'
  strength: number
  priority?: number
  key: string
  at: number
  label: string
}

// Keys identify local occurrences; the public projection lives in triggers.ts.
export function opportunities(rhythm: Rhythm, now: number, people: boolean, mood: boolean) {
  const cues = [...occasionCues(rhythm, now), ...habitCues(rhythm, now)]
  if (mood) cues.push(...feelingCues(rhythm, now))
  if (people) cues.push(...longingCues(rhythm, now))
  return cues.sort((a, b) => a.at - b.at)
}

const consume = { feeling: reviewFeeling, longing: reviewLonging, habit: reviewHabit, occasion: reviewOccasion }

export function reviewCues(rhythm: Rhythm, seen: (Cue & { kind: PersonalCue })[]) {
  for (const cue of seen) consume[cue.kind](rhythm, cue)
}
