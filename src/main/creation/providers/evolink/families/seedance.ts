import { adaptive, hd, referenceSeconds, refs, sd, seconds, uhd, video, videoFormat, type Route } from '../profile'

const draft: Partial<Route> = {
  options: { ...videoFormat, draft: ['true', 'false'] },
  conflicts: uhd.filter(size => size !== '480p').map(size => ['draft', 'true', 'resolution', size])
}
const format = { options: videoFormat }
const flash = refs(10, 5, 5, 0)
const legacy = { ...refs(9, 3, 3), requireAnyOfTypes: ['image', 'video'] }
const low = ['480p', '720p']

function edition(version: string, sizes: string[], references: Route['references'], delivery?: Partial<Route>) {
  const id = 'seedance-' + version + '-'
  const is20 = version.startsWith('2.0')
  const max = is20 ? 15 : 30
  const times = seconds(4, max)
  const options = { ...delivery, generateAudio: true }
  return [
    video('Seedance', id + 'text-to-video', 't2v', times, sizes, adaptive, options),
    video('Seedance', id + 'image-to-video', 'i2v', times, sizes, is20 ? adaptive : ['adaptive'], options),
    video('Seedance', id + 'reference-to-video', 'm2v', times, sizes, adaptive,
      { ...options, references, check: referenceSeconds(max) })
  ]
}

export const seedance = [
  ...edition('2.6', [...hd, '4k'], refs(30, 10, 10, 0), format),
  ...edition('2.6-flash', sd, flash, format),
  ...edition('2.5', uhd, refs(30, 10, 10), draft),
  ...edition('2.5-flash', low, flash, format),
  ...edition('2.0', uhd, legacy),
  ...edition('2.0-fast', low, legacy),
  ...edition('2.0-mini', low, legacy)
]
