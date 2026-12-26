import type { CslItem, CslItemType, CslName } from '../types'
import { fetchJsonOrNull } from '../network/http'
import { cleanDoi, slugId } from '../shared/text'

const OPENALEX_API = 'https://api.openalex.org'
const MAILTO = 'nassila-app@users.noreply.github.com'
const HEADERS = { 'User-Agent': `Nassila/1.0 (mailto:${MAILTO})`, Accept: 'application/json' }
const MAX_ABSTRACT_TOKENS = 5000

interface OpenAlexWork {
  id: string
  doi?: string
  title?: string
  display_name?: string
  publication_year?: number
  type?: string
  authorships?: { author: { display_name?: string } }[]
  primary_location?: {
    source?: { display_name?: string; issn_l?: string; host_organization_name?: string }
    landing_page_url?: string
  }
  biblio?: { volume?: string; issue?: string; first_page?: string; last_page?: string }
  host_venue?: { publisher?: string }
  open_access?: { oa_url?: string }
  abstract_inverted_index?: Record<string, number[]>
  ids?: { doi?: string; pmid?: string }
}

const OPENALEX_TYPES: Record<string, CslItemType> = {
  'journal-article': 'article-journal',
  article: 'article-journal',
  'book-chapter': 'chapter',
  book: 'book',
  'proceedings-article': 'paper-conference',
  proceedings: 'paper-conference',
  dissertation: 'thesis',
  dataset: 'dataset',
  report: 'report',
  standard: 'standard',
  preprint: 'article',
  'posted-content': 'article',
  review: 'review',
  editorial: 'article-journal',
  letter: 'article-journal',
  'peer-review': 'review',
  paratext: 'document',
  grant: 'report',
  other: 'document'
}

function mapAuthors(authorships?: OpenAlexWork['authorships']): CslName[] {
  return (authorships ?? []).map((a) => {
    const name = a.author.display_name ?? ''
    const parts = name.split(' ')
    return parts.length >= 2
      ? { family: parts[parts.length - 1], given: parts.slice(0, -1).join(' ') }
      : { literal: name }
  })
}

function reconstructAbstract(invertedIndex?: Record<string, number[]>): string | undefined {
  if (!invertedIndex) return undefined
  const words: [number, string][] = []
  for (const [word, positions] of Object.entries(invertedIndex)) {
    for (const pos of positions) {
      words.push([pos, word])
      if (words.length > MAX_ABSTRACT_TOKENS) return undefined
    }
  }
  if (words.length === 0) return undefined
  words.sort((a, b) => a[0] - b[0])
  return words.map(([, w]) => w).join(' ')
}

export async function searchOpenAlex(query: string, type?: string, rows = 5): Promise<CslItem[]> {
  const filter = type ? `&filter=type:${type}` : ''
  const data = await fetchJsonOrNull<{ results: OpenAlexWork[] }>(
    `${OPENALEX_API}/works?search=${encodeURIComponent(query)}&per_page=${rows}${filter}&mailto=${MAILTO}`,
    { headers: HEADERS }
  )
  return (data?.results ?? []).map(workToCsl)
}

export async function resolveOpenAlexDoi(doi: string): Promise<CslItem | null> {
  const data = await fetchJsonOrNull<OpenAlexWork>(
    `${OPENALEX_API}/works/doi:${encodeURIComponent(doi)}?mailto=${MAILTO}`,
    { headers: HEADERS }
  )
  return data ? workToCsl(data) : null
}

export async function resolveOpenAlexPmid(pmid: string): Promise<CslItem | null> {
  const cleaned = pmid.replace(/\D/g, '')
  if (!/^\d+$/.test(cleaned)) return null
  const data = await fetchJsonOrNull<OpenAlexWork>(
    `${OPENALEX_API}/works/pmid:${encodeURIComponent(cleaned)}?mailto=${MAILTO}`,
    { headers: HEADERS }
  )
  return data ? workToCsl(data) : null
}

function workToCsl(work: OpenAlexWork): CslItem {
  const doi = cleanDoi(work.doi ?? work.ids?.doi ?? '')
  const source = work.primary_location?.source
  const biblio = work.biblio
  const page = biblio?.first_page
    ? biblio.last_page
      ? `${biblio.first_page}-${biblio.last_page}`
      : biblio.first_page
    : undefined

  return {
    id: work.id
      ? `openalex-${work.id.replace(/^https?:\/\/openalex\.org\//, '')}`
      : slugId('openalex', doi),
    type: OPENALEX_TYPES[work.type ?? ''] ?? 'article-journal',
    title: work.title ?? work.display_name,
    author: mapAuthors(work.authorships),
    DOI: doi || undefined,
    issued: work.publication_year ? { 'date-parts': [[work.publication_year]] } : undefined,
    abstract: reconstructAbstract(work.abstract_inverted_index),
    'container-title': source?.display_name,
    ISSN: source?.issn_l,
    URL: work.primary_location?.landing_page_url ?? work.open_access?.oa_url,
    publisher: work.host_venue?.publisher ?? source?.host_organization_name,
    volume: biblio?.volume,
    issue: biblio?.issue,
    page,
    PMID: work.ids?.pmid?.replace(/^https?:\/\/pubmed\.ncbi\.nlm\.nih\.gov\//, ''),
    _sourceFormat: 'doi',
    _parseConfidence: 0.9
  }
}
