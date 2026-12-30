// Elapsed time and half-life use the same unit.
export function retention(elapsed: number, halfLife: number): number {
  return 0.5 ** (elapsed / halfLife)
}
