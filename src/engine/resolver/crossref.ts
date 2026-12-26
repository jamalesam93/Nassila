import type { CslItem, CslName } from '../types'
import { fetchJsonOrNull } from '../network/http'
import { slugId } from '../shared/text'

const CROSSREF_API = 'https://api.crossref.org/works'
const HEADERS = {
  'User-Agent': 'Nassila/1.0 (mailto:nassila-app@users.noreply.github.com)',
  Accept: 'application/json'
}

interface CrossRefWork {
  DOI: string
  type: string
  title?: string[]
  author?: { given?: string; family?: string; name?: string }[]
  'container-title'?: string[]
  volume?: string
  issue?: string
  page?: string
  published?: { 'date-parts'?: number[][] }
  'published-print'?: { 'date-parts'?: number[][] }
  'published-online'?: { 'date-parts'?: number[][] }
  ISSN?: string[]
  ISBN?: string[]
  publisher?: string
  'publisher-location'?: string
  abstract?: string
  URL?: string
}

const CROSSREF_TYPES: Record<string, string> = {
  'journal-article': 'article-journal',
  'book-chapter': 'chapter',
  'proceedings-article': 'paper-conference',
  'posted-content': 'article',
  monograph: 'book',
  'edited-book': 'book',
  'reference-book': 'book',
  book: 'book',
  report: 'report',
  dataset: 'dataset',
  dissertation: 'thesis',
  standard: 'standard',
  'peer-review': 'review'
}

function mapAuthors(authors?: CrossRefWork['author']): CslName[] {
  return (authors ?? []).map((a) => (a.name ? { literal: a.name } : { family: a.family ?? '', given: a.given ?? '' }))
}

function workToCsl(work: CrossRefWork, idDoi: string, full: boolean): CslItem {
  const dateParts =
    work.published?.['date-parts'] ??
    work['published-print']?.['date-parts'] ??
    (full ? work['published-online']?.['date-parts'] : undefined)

  return {
    id: slugId('doi', idDoi),
    type: (CROSSREF_TYPES[work.type] ?? 'article') as CslItem['type'],
    title: work.title?.[0],
    author: mapAuthors(work.author),
    'container-title': work['container-title']?.[0],
    volume: work.volume,
    issue: work.issue,
    page: work.page,
    DOI: work.DOI,
    ...(full
      ? {
          ISSN: work.ISSN?.[0],
          ISBN: work.ISBN?.[0],
          publisher: work.publisher,
          'publisher-place': work['publisher-location'],
          URL: work.URL,
          abstract: work.abstract
        }
      : {}),
    issued: dateParts ? { 'date-parts': dateParts } : undefined,
    _sourceFormat: 'doi',
    _parseConfidence: 1.0
  }
}

export async function resolveDoi(doi: string): Promise<CslItem | null> {
  const data = await fetchJsonOrNull<{ message: CrossRefWork }>(
    `${CROSSREF_API}/${encodeURIComponent(doi)}`,
    { headers: HEADERS }
  )
  return data?.message ? workToCsl(data.message, doi, true) : null
}

export async function searchCrossRef(
  query: string,
  rows = 5,
  options: { bibliographic?: boolean } = {}
): Promise<CslItem[]> {
  // `query.bibliographic` tolerates messy whole-reference strings better than generic `query`.
  const param = options.bibliographic ? 'query.bibliographic' : 'query'
  const data = await fetchJsonOrNull<{ message: { items: CrossRefWork[] } }>(
    `${CROSSREF_API}?${param}=${encodeURIComponent(query)}&rows=${rows}`,
    { headers: HEADERS }
  )
  if (!data?.message?.items) return []
  return data.message.items.filter((w) => w.DOI).map((w) => workToCsl(w, w.DOI, false))
}
