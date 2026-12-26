import type { CslItem, CslItemType, CslName } from '../types'
import { foldArabicIndicDigits } from '../shared/text'
import { parsePlainText } from '../parser/plain-text'

export type InTextCitationKind = 'numeric' | 'author-year' | 'unknown'

export interface ParsedInTextCitation {
  kind: InTextCitationKind
  raw: string
  start: number
  end: number
  numbers?: number[]
  authorFamilyNames?: string[]
  year?: number
  yearSuffix?: string
  locator?: string
  confidence: 'high' | 'medium' | 'low'
}

export interface IrOutlineItem {
  label: string
  level: number
  utf16Offset: number
  utf16Length: number
  role: string
}

export interface IrCslAuthor {
  family?: string
  given?: string
  literal?: string
}

export interface IrCslEntry {
  entry_type: string
  authors?: IrCslAuthor[]
  year?: string
  is_hijri?: boolean
  title?: string
  container_title?: string
  publisher?: string
  doi?: string
  url?: string
  volume?: string
  issue?: string
  pages?: string
}

export interface IrBibEntry {
  key: string
  raw: string
  block_id: number
  csl?: IrCslEntry | null
}

export interface IrReferenceSection {
  header_block_id?: number
  header_text: string
  heading_level?: number
  chapter_hint?: string
  entries: IrBibEntry[]
}

export type IrCitationKind =
  | 'numeric_bracket'
  | 'numeric_superscript'
  | 'numeric_paren'
  | 'markdown_footnote'
  | 'word_footnote'
  | 'endnote'
  | 'author_year'

export interface IrInTextCitation {
  kind: IrCitationKind
  raw: string
  block_id: number
  start: number
  end: number
  numbers?: number[]
  authors?: string[]
  year?: number
  is_hijri?: boolean
  locator?: string
}

export interface IrCitationMapping {
  citation_index: number
  matched_keys: string[]
  ambiguous_candidates?: string[]
  warning?: string
}

export interface DocumentIr {
  schema_version?: string
  source_format?: string
  sha256?: string
  language_profile?: {
    ar_chars: number
    en_chars: number
    ar_ratio: number
    primary_script: string
  }
  blocks: Array<{
    id: number
    page?: number
    kind: unknown
    role: string
    text: string
    rtl?: boolean
  }>
  reference_sections: IrReferenceSection[]
  citations: IrInTextCitation[]
  citation_mappings: IrCitationMapping[]
  warnings?: Array<{ code: string; message: string; severity: string; page?: number; block_id?: number }>
}

export interface BibEntryLike {
  key: string
  raw: string
  item?: CslItem
}

export interface CitationMappingLike {
  citation: ParsedInTextCitation
  matchedBibKeys: string[]
  ambiguity?: { candidates: string[]; reason: string }
  warnings: Array<{ message: string; citationRaw: string }>
}

function mapIrEntryType(entryType?: string): CslItemType {
  switch ((entryType ?? '').toLowerCase()) {
    case 'article-journal':
    case 'article':
      return 'article-journal'
    case 'book':
      return 'book'
    case 'chapter':
      return 'chapter'
    case 'paper-conference':
      return 'paper-conference'
    case 'thesis':
      return 'thesis'
    case 'report':
      return 'report'
    case 'dataset':
      return 'dataset'
    case 'software':
      return 'software'
    case 'webpage':
    case 'post-weblog':
      return 'webpage'
    case 'legislation':
    case 'bill':
    case 'regulation':
      return 'legislation'
    case 'legal_case':
      return 'legal_case'
    case 'patent':
      return 'patent'
    default:
      return 'article-journal'
  }
}

export function cslItemFromIrEntry(entry: IrBibEntry, index: number): CslItem {
  const csl = entry.csl
  const raw = entry.raw.trim()
  const authors: CslName[] = (csl?.authors ?? [])
    .map((a) => {
      if (a.literal?.trim()) return { literal: a.literal.trim() }
      if (a.family?.trim() || a.given?.trim()) {
        return {
          ...(a.family?.trim() ? { family: a.family.trim() } : {}),
          ...(a.given?.trim() ? { given: a.given.trim() } : {})
        }
      }
      return null
    })
    .filter((a): a is CslName => a !== null)

  const parsedYear = csl?.year ? Number.parseInt(foldArabicIndicDigits(csl.year).replace(/[^\d]/g, ''), 10) : NaN
  const item: CslItem = {
    id: entry.key?.trim() || `ref-${index + 1}`,
    type: mapIrEntryType(csl?.entry_type),
    _original: raw
  }
  if (authors.length > 0) item.author = authors
  if (csl?.title?.trim()) item.title = csl.title.trim()
  if (csl?.container_title?.trim()) item['container-title'] = csl.container_title.trim()
  if (csl?.publisher?.trim()) item.publisher = csl.publisher.trim()
  if (csl?.doi?.trim()) item.DOI = csl.doi.trim()
  if (csl?.url?.trim()) item.URL = csl.url.trim()
  if (csl?.volume?.trim()) item.volume = csl.volume.trim()
  if (csl?.issue?.trim()) item.issue = csl.issue.trim()
  if (csl?.pages?.trim()) item.page = csl.pages.trim()
  if (Number.isFinite(parsedYear)) {
    item.issued = {
      'date-parts': [[parsedYear]],
      ...(csl?.is_hijri && csl.year ? { raw: csl.year } : {})
    }
  } else if (csl?.year?.trim()) {
    item.issued = { raw: csl.year.trim() }
  }
  return item
}

export async function bibEntriesFromDocumentIr(ir: DocumentIr): Promise<BibEntryLike[]> {
  const rawEntries: IrBibEntry[] = ir.reference_sections.flatMap((section) => section.entries)
  if (rawEntries.length === 0) return []

  const results: BibEntryLike[] = []
  for (let i = 0; i < rawEntries.length; i++) {
    const entry = rawEntries[i]!
    const hasRichCsl = Boolean(entry.csl && (entry.csl.title || entry.csl.doi || (entry.csl.authors?.length ?? 0) > 0))
    if (hasRichCsl) {
      results.push({ key: entry.key, raw: entry.raw, item: cslItemFromIrEntry(entry, i) })
      continue
    }
    const parsed = await parsePlainText(entry.raw)
    const fallbackItem = parsed.items[0]
      ? { ...parsed.items[0], id: entry.key || parsed.items[0].id, _original: entry.raw }
      : entry.csl
        ? cslItemFromIrEntry(entry, i)
        : undefined
    results.push({ key: entry.key, raw: entry.raw, item: fallbackItem })
  }
  return results
}

function normalizeForMatch(s: string): string {
  return foldArabicIndicDigits(s)
    .toLowerCase()
    .normalize('NFKD')
    .replace(/\p{Diacritic}/gu, '')
    .replace(/[^\p{Script=Arabic}a-z0-9\s]+/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim()
}

function toParsedInTextCitation(cit: IrInTextCitation, span: [number, number] | undefined): ParsedInTextCitation {
  const isNumeric = cit.kind !== 'author_year'
  return {
    kind: isNumeric ? 'numeric' : 'author-year',
    raw: cit.raw,
    start: span?.[0] ?? 0,
    end: span?.[1] ?? 0,
    ...(cit.numbers && cit.numbers.length > 0 ? { numbers: cit.numbers } : {}),
    ...(cit.authors && cit.authors.length > 0 ? { authorFamilyNames: cit.authors } : {}),
    ...(cit.year !== undefined ? { year: cit.year } : {}),
    ...(cit.locator ? { locator: cit.locator } : {}),
    confidence: 'high'
  }
}

export function mappingsFromDocumentIr(
  ir: DocumentIr,
  citationUtf16Spans: [number, number][] = [],
  libraryEntries?: BibEntryLike[]
): CitationMappingLike[] {
  if (libraryEntries) {
    const byNumber = new Map<number, BibEntryLike>()
    for (const entry of libraryEntries) {
      const n = Number.parseInt(foldArabicIndicDigits(entry.key).replace(/[^\d]/g, ''), 10)
      if (Number.isFinite(n)) byNumber.set(n, entry)
    }
    return ir.citations.map((cit, idx) => {
      const parsed = toParsedInTextCitation(cit, citationUtf16Spans[idx])
      const warnings: Array<{ message: string; citationRaw: string }> = []
      const matchedBibKeys: string[] = []

      if (parsed.kind === 'numeric' && parsed.numbers) {
        for (const n of parsed.numbers) {
          const hit = byNumber.get(n)
          if (hit) matchedBibKeys.push(hit.key)
          else warnings.push({ citationRaw: parsed.raw, message: `No bibliography entry found for [${n}]` })
        }
        return { citation: parsed, matchedBibKeys: Array.from(new Set(matchedBibKeys)), warnings }
      }

      if (parsed.kind === 'author-year' && parsed.authorFamilyNames?.length && parsed.year) {
        const familyNorm = normalizeForMatch(parsed.authorFamilyNames[0]!)
        const yearStr = String(parsed.year)
        const candidates = libraryEntries.filter((e) => {
          const hay = normalizeForMatch(e.raw)
          return hay.includes(yearStr) && hay.includes(familyNorm)
        })
        if (candidates.length === 1) {
          return { citation: parsed, matchedBibKeys: [candidates[0]!.key], warnings }
        }
        if (candidates.length > 1) {
          return {
            citation: parsed,
            matchedBibKeys: [],
            ambiguity: {
              candidates: candidates.map((c) => c.key),
              reason: `Multiple bibliography entries match ${parsed.authorFamilyNames[0]} ${parsed.year}`
            },
            warnings
          }
        }
        warnings.push({ citationRaw: parsed.raw, message: `No bibliography entry found for ${parsed.authorFamilyNames[0]} ${parsed.year}` })
      }
      return { citation: parsed, matchedBibKeys, warnings }
    })
  }

  const mappingByIdx = new Map<number, IrCitationMapping>()
  for (const m of ir.citation_mappings) {
    mappingByIdx.set(m.citation_index, m)
  }

  return ir.citations.map((cit, idx) => {
    const parsed = toParsedInTextCitation(cit, citationUtf16Spans[idx])
    const m = mappingByIdx.get(idx)
    const warnings = m?.warning ? [{ citationRaw: parsed.raw, message: m.warning }] : []
    const matchedBibKeys = m ? Array.from(new Set(m.matched_keys)) : []
    const ambig = m?.ambiguous_candidates ?? []
    if (matchedBibKeys.length === 0 && ambig.length > 0) {
      return {
        citation: parsed,
        matchedBibKeys: [],
        ambiguity: {
          candidates: ambig,
          reason: m?.warning ?? `Multiple bibliography entries match ${parsed.raw}`
        },
        warnings
      }
    }
    return { citation: parsed, matchedBibKeys, warnings }
  })
}

export function hasUnmatchedCitations(ir: DocumentIr): boolean {
  if (ir.citations.length === 0) return false
  const matched = new Set<number>()
  for (const m of ir.citation_mappings) {
    if (m.matched_keys.length > 0) matched.add(m.citation_index)
  }
  return ir.citations.some((_, idx) => !matched.has(idx))
}
