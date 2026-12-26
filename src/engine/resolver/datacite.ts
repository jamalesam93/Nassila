import type { CslItem, CslItemType, CslName } from '../types'
import { fetchJsonOrNull } from '../network/http'
import { slugId } from '../shared/text'

const DATACITE_API = 'https://api.datacite.org/dois'
const HEADERS = { Accept: 'application/json' }

interface DataCiteAttributes {
  doi: string
  titles?: { title: string }[]
  creators?: { name?: string; givenName?: string; familyName?: string; nameType?: string }[]
  publisher?: { name?: string } | string
  publicationYear?: number
  types?: { resourceTypeGeneral?: string; resourceType?: string }
  descriptions?: { description: string }[]
  url?: string
  version?: string
  container?: { title?: string; volume?: string; issue?: string; firstPage?: string; lastPage?: string }
}

const DATACITE_TYPES: Record<string, CslItemType> = {
  Dataset: 'dataset',
  Software: 'software',
  Text: 'report',
  Report: 'report',
  Dissertation: 'thesis',
  Book: 'book',
  BookChapter: 'chapter',
  ConferencePaper: 'paper-conference',
  ConferenceProceeding: 'paper-conference',
  JournalArticle: 'article-journal',
  Preprint: 'article',
  Standard: 'standard',
  Collection: 'collection',
  Image: 'graphic',
  Audiovisual: 'motion_picture',
  Sound: 'song',
  InteractiveResource: 'software',
  Model: 'dataset',
  Workflow: 'software',
  OutputManagementPlan: 'report',
  PeerReview: 'review',
  Other: 'document',
  ComputationalNotebook: 'software'
}

const DATACITE_PREFIXES = [
  '10.5281/', '10.5282/', '10.48550/', '10.6084/', '10.5066/', '10.5061/',
  '10.17632/', '10.7910/', '10.5072/', '10.15468/', '10.14454/', '10.22002/',
  '10.4121/', '10.25384/', '10.17605/', '10.24433/', '10.25430/', '10.5255/',
  '10.23728/', '10.25495/'
]

function mapCreators(creators?: DataCiteAttributes['creators']): CslName[] {
  return (creators ?? []).map((c) =>
    c.nameType === 'Organizational' || (!c.familyName && c.name)
      ? { literal: c.name ?? '' }
      : { family: c.familyName ?? '', given: c.givenName ?? '' }
  )
}

function attrToCsl(attr: DataCiteAttributes, idDoi: string, full: boolean): CslItem {
  const publisher = typeof attr.publisher === 'string' ? attr.publisher : attr.publisher?.name
  const resType = attr.types?.resourceType
  const type = /\bpre-?print\b/i.test(resType ?? '')
    ? 'article'
    : (DATACITE_TYPES[attr.types?.resourceTypeGeneral ?? ''] ?? 'document')
  const c = full ? attr.container : undefined
  const page = c?.firstPage ? (c.lastPage ? `${c.firstPage}-${c.lastPage}` : c.firstPage) : undefined

  return {
    id: slugId('datacite', idDoi),
    type,
    title: attr.titles?.[0]?.title,
    author: mapCreators(attr.creators),
    DOI: attr.doi,
    URL: attr.url,
    publisher,
    version: attr.version,
    ...(full ? { abstract: attr.descriptions?.[0]?.description } : {}),
    'container-title': c?.title,
    volume: c?.volume,
    issue: c?.issue,
    page,
    genre: resType,
    issued: attr.publicationYear ? { 'date-parts': [[attr.publicationYear]] } : undefined,
    _sourceFormat: 'doi',
    _parseConfidence: 1.0
  }
}

export function isDataCiteDoi(doi: string): boolean {
  return DATACITE_PREFIXES.some((p) => doi.startsWith(p))
}

export async function resolveDataCiteDoi(doi: string): Promise<CslItem | null> {
  const data = await fetchJsonOrNull<{ data: { attributes: DataCiteAttributes } }>(
    `${DATACITE_API}/${encodeURIComponent(doi)}`,
    { headers: HEADERS }
  )
  return data?.data?.attributes ? attrToCsl(data.data.attributes, doi, true) : null
}

export async function searchDataCite(query: string, resourceType?: string, rows = 5): Promise<CslItem[]> {
  const filter = resourceType ? `&resource-type-id=${encodeURIComponent(resourceType)}` : ''
  const data = await fetchJsonOrNull<{ data: { attributes: DataCiteAttributes }[] }>(
    `${DATACITE_API}?query=${encodeURIComponent(query)}&page[size]=${rows}${filter}`,
    { headers: HEADERS }
  )
  return (data?.data ?? []).map((entry) => attrToCsl(entry.attributes, entry.attributes.doi, false))
}
