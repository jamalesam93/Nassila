/** Lowercase, strip non-alphanumeric except spaces, collapse whitespace (matches duplicate-detection normalization). */
export function normalizeText(s: string): string {
  return s
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Unicode-aware normalization preserving Arabic letters & ASCII alphanumerics. */
export function normalizeUnicodeText(s: string): string {
  return foldArabicIndicDigits(s)
    .toLowerCase()
    .normalize('NFKD')
    .replace(/\p{Diacritic}/gu, '')
    .replace(/[^\p{Script=Arabic}a-z0-9\s]+/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Normalization for predatory journal / publisher matching: also drops a leading "the". */
export function normalizePredatoryPhrase(s: string): string {
  return normalizeText(s.replace(/^\s*the\s+/i, ''))
}

/** Strip URL/doi: prefix and trailing punctuation from a DOI string. */
export function cleanDoi(raw: string): string {
  return raw
    .trim()
    .replace(/^https?:\/\/(?:dx\.)?doi\.org\//i, '')
    .replace(/^(?:urn:)?doi:\s*/i, '')
    .split(/[?#]/)[0]!
    .replace(/[.,;)\]]+$/, '')
    .replace(/\/$/, '')
}

/** Token-level Dice similarity over words longer than 2 characters. */
export function diceSimilarity(a: string | undefined, b: string | undefined): number {
  const tok = (v: string | undefined) =>
    new Set(normalizeUnicodeText(v ?? '').split(/\s+/).filter((w) => w.length > 2))
  const left = tok(a)
  const right = tok(b)
  if (left.size === 0 || right.size === 0) return 0
  let overlap = 0
  for (const w of left) if (right.has(w)) overlap += 1
  return (2 * overlap) / (left.size + right.size)
}

export function slugId(prefix: string, raw: string): string {
  return `${prefix}-${raw.replace(/[^a-zA-Z0-9]/g, '-')}`
}

export function issuedYear(item: { issued?: { 'date-parts'?: (number | string)[][] } }): number | undefined {
  const y = item.issued?.['date-parts']?.[0]?.[0]
  return typeof y === 'number' ? y : undefined
}

export function normalizedLevenshtein(a: string, b: string): number {
  if (a === b) return 1
  const maxLen = Math.max(a.length, b.length)
  if (maxLen === 0) return 1

  let prev = Array.from({ length: b.length + 1 }, (_, j) => j)
  for (let i = 1; i <= a.length; i++) {
    const curr = [i]
    for (let j = 1; j <= b.length; j++) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1
      curr[j] = Math.min(prev[j]! + 1, curr[j - 1]! + 1, prev[j - 1]! + cost)
    }
    prev = curr
  }
  return 1 - prev[b.length]! / maxLen
}

/** Map Arabic-Indic / Eastern Arabic-Indic digits to ASCII (1:1, offsets preserved). */
export function foldArabicIndicDigits(text: string): string {
  return text.replace(/[\u0660-\u0669\u06F0-\u06F9]/g, (ch) => {
    const code = ch.charCodeAt(0)
    return String(code >= 0x06f0 ? code - 0x06f0 : code - 0x0660)
  })
}

export function stripHtml(html: string): string {
  return html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim()
}

export function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}
