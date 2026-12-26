// Radix-2 transform. The inverse omits division by N: only the ranking is used.
function fft(real: Float64Array, imag: Float64Array, inverse = false) {
  const n = real.length
  for (let i = 1, j = 0; i < n; i++) {
    let bit = n / 2
    while (j >= bit) { j -= bit; bit /= 2 }
    j += bit
    if (i < j) {
      const re = real[i], im = imag[i]
      real[i] = real[j]; imag[i] = imag[j]
      real[j] = re; imag[j] = im
    }
  }
  for (let width = 2; width <= n; width *= 2) {
    const angle = (inverse ? 2 : -2) * Math.PI / width
    const cos = Math.cos(angle), sin = Math.sin(angle)
    for (let base = 0; base < n; base += width) {
      let c = 1, s = 0
      for (let i = base; i < base + width / 2; i++) {
        const j = i + width / 2
        const re = c * real[j] - s * imag[j], im = s * real[j] + c * imag[j]
        real[j] = real[i] - re; imag[j] = imag[i] - im
        real[i] += re; imag[i] += im
        const next = c * cos - s * sin
        s = c * sin + s * cos
        c = next
      }
    }
  }
}

// Each target block sees the entire allowed reference margin. Accumulate
// conj(A) * B before inversion, so every lag is scored at full resolution
// with O(radius) scratch space even for multi-hour recordings.
function candidates(a: Float64Array, b: Float64Array, lo: number, hi: number) {
  const span = hi - lo
  const n = 2 ** Math.ceil(Math.log2(Math.max(2048, span * 2)))
  const step = n - span
  const ar = new Float64Array(n), ai = new Float64Array(n)
  const br = new Float64Array(n), bi = new Float64Array(n)
  const real = new Float64Array(n), imag = new Float64Array(n)
  for (let start = 0; start < Math.min(a.length, b.length - lo); start += step) {
    ar.fill(0); ai.fill(0); br.fill(0); bi.fill(0)
    ar.set(a.subarray(start, start + step))
    const from = start + lo
    br.set(b.subarray(Math.max(0, from), from + n), Math.max(0, -from))
    fft(ar, ai); fft(br, bi)
    for (let i = 0; i < n; i++) {
      real[i] += ar[i] * br[i] + ai[i] * bi[i]
      imag[i] += ar[i] * bi[i] - ai[i] * br[i]
    }
  }
  fft(real, imag, true)
  const best: number[] = []
  for (let i = 0; i <= span; i++) {
    let at = best.length
    while (at && real[best[at - 1]] < real[i]) at--
    if (at < 8) {
      best.splice(at, 0, i)
      if (best.length > 8) best.pop()
    }
  }
  // Include the nearest tie even when many periodic peaks differ only by FFT roundoff.
  const threshold = real[best[0]] * (1 - 1e-9)
  let nearest = best[0]
  for (let i = 0; i <= span; i++) {
    if (real[i] >= threshold && Math.abs(i + lo) < Math.abs(nearest + lo)) nearest = i
  }
  if (!best.includes(nearest)) best.push(nearest)
  return best.map(i => i + lo)
}

/** Normalized zero-padded onset correlation. Positive lag moves the target later. */
export function align(a: Float64Array, b: Float64Array, radius: number) {
  const lo = -Math.min(radius, a.length - 1), hi = Math.min(radius, b.length - 1)
  const energy = (x: Float64Array) => x.reduce((sum, value) => sum + value * value, 0)
  const scale = Math.sqrt(energy(a) * energy(b))
  if (!scale) return { lag: 0, score: 0 }
  let lag = 0, best = 0
  function measure(d: number) {
    const end = Math.min(a.length, b.length - d)
    let dot = 0
    for (let i = Math.max(0, -d); i < end; i++) dot += a[i] * b[i + d]
    if (dot > best || (dot === best && (Math.abs(d) < Math.abs(lag) || d === -lag && d < lag))) {
      best = dot
      lag = d
    }
  }
  if (hi - lo <= 8 || (hi - lo + 1) * Math.min(a.length, b.length) <= 4_000_000) {
    for (let d = lo; d <= hi; d++) measure(d)
  } else {
    for (const d of candidates(a, b, lo, hi)) measure(d)
  }
  return { lag, score: best / scale }
}
