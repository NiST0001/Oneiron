const repository = 'NiST0001/Pion'
export const releasePage = `https://github.com/${repository}/releases/latest`

// GitHub's latest endpoint selects the published, non-prerelease release.
export async function checkForUpdate(current: string) {
  const response = await fetch(`https://api.github.com/repos/${repository}/releases/latest`, {
    headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'Oneiron' },
    signal: AbortSignal.timeout(15000)
  })
  if (!response.ok) throw new Error(`GitHub Releases: HTTP ${response.status}`)
  const release = await response.json() as { tag_name: string }
  const latest = release.tag_name.replace(/^v/, '')
  const stable = /^(\d+)\.(\d+)\.(\d+)$/
  const installed = /^(\d+)\.(\d+)\.(\d+)(-[\w.-]+)?(?:\+[\w.-]+)?$/.exec(current)
  if (!installed || !stable.test(latest)) throw new Error('Invalid Oneiron release version')
  const parts = latest.split('.')
  for (const [index, part] of parts.entries()) {
    const difference = Number(part) - Number(installed[index + 1])
    if (difference) return { latest, available: difference > 0 }
  }
  return { latest, available: Boolean(installed[4]) }
}
