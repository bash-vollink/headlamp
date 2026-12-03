// Small fuzzy matcher for host-filtered extension lists (the main search uses
// nucleo in Rust). Subsequence match with bonuses for prefix, word starts and runs.

export function fuzzyScore(query: string, text: string): number | null {
  if (!query) return 0
  const q = query.toLowerCase()
  const t = text.toLowerCase()
  let score = 0
  let ti = 0
  let run = 0
  for (let qi = 0; qi < q.length; qi++) {
    const c = q[qi]
    if (c === ' ') continue
    const found = t.indexOf(c, ti)
    if (found < 0) return null
    const wordStart = found === 0 || /[\s\-_./@]/.test(t[found - 1])
    run = found === ti ? run + 1 : 0
    score += 1 + (wordStart ? 8 : 0) + run * 4 - Math.min(found - ti, 6) * 0.5
    if (found === 0 && qi === 0) score += 10
    ti = found + 1
  }
  return score - t.length * 0.01
}

export function fuzzyFilter<T>(items: T[], query: string, fields: (item: T) => (string | undefined)[]): T[] {
  const q = query.trim()
  if (!q) return items
  const scored: { item: T; score: number }[] = []
  for (const item of items) {
    let best: number | null = null
    fields(item).forEach((f, i) => {
      if (!f) return
      const s = fuzzyScore(q, f)
      // Title (first field) counts most.
      if (s != null) best = Math.max(best ?? -Infinity, i === 0 ? s : s - 4)
    })
    if (best != null) scored.push({ item, score: best })
  }
  return scored.sort((a, b) => b.score - a.score).map((s) => s.item)
}
