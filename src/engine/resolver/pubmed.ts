import type { CslItem, CslName } from '../types'
import { fetchJsonOrNull } from '../network/http'
import { cleanDoi, diceSimilarity, issuedYear } from '../shared/text'

const EUTILS_BASE = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils'

interface PubMedArticleId {
  idtype: string
  value: string
}

interface PubMedArticle {
  uid: string
  title: string
  authors: { name: string; authtype: string }[]
  source: string
  volume: string
  issue: string
  pages: string
  pubdate: string
  doi?: string
  elocationid?: string
  articleids?: PubMedArticleId[]
  fulljournalname: string
  sortpubdate: string
}

interface PubMedSearchResponse {
  esearchresult?: { idlist?: string[] }
}

function extractIdFromArticle(article: PubMedArticle, kind: 'doi' | 'pmc'): string | undefined {
  const fromIds = article.articleids?.find((id) => id.idtype?.toLowerCase() === kind)?.value
  if (fromIds?.trim()) {
    return kind === 'doi' ? cleanDoi(fromIds) : fromIds.replace(/^PMC/i, 'PMC').trim()
  }
  if (kind === 'doi') {
    if (article.doi?.trim()) return article.doi.trim()
    return article.elocationid?.match(/\b10\.\d{4,}\/[^\s,;]+/)?.[0]
  }
  return undefined
}

function buildPubMedSearchTerm(item: CslItem): string | null {
  if (!item.title) return null
  const parts = [`"${item.title}"[Title]`]
  const author = item.author?.[0]?.family ?? item.author?.[0]?.literal
  const year = issuedYear(item)
  if (author) parts.push(`${author}[Author]`)
  if (year) parts.push(`${year}[DP]`)
  return parts.join(' AND ')
}

export async function resolvePmid(pmid: string): Promise<CslItem | null> {
  const cleaned = pmid.replace(/^pmid:?\s*/i, '').replace(/\D/g, '')
  if (!/^\d+$/.test(cleaned)) return null

  const data = await fetchJsonOrNull<{ result: Record<string, PubMedArticle> }>(
    `${EUTILS_BASE}/esummary.fcgi?db=pubmed&id=${cleaned}&retmode=json`
  )
  const article = data?.result?.[cleaned]
  if (!article?.title) return null

  const authors: CslName[] = (article.authors ?? []).map((a) => {
    const parts = a.name.split(' ')
    return { family: parts[0], given: parts.slice(1).join(' ') }
  })
  const yearMatch = article.sortpubdate?.match(/^(\d{4})/) ?? article.pubdate?.match(/^(\d{4})/)
  const year = yearMatch ? parseInt(yearMatch[1], 10) : undefined

  return {
    id: `pmid-${cleaned}`,
    type: 'article-journal',
    title: article.title,
    author: authors,
    'container-title': article.fulljournalname || article.source,
    volume: article.volume || undefined,
    issue: article.issue || undefined,
    page: article.pages || undefined,
    DOI: extractIdFromArticle(article, 'doi'),
    PMID: cleaned,
    PMCID: extractIdFromArticle(article, 'pmc'),
    issued: year ? { 'date-parts': [[year]] } : undefined,
    _sourceFormat: 'pmid',
    _parseConfidence: 1.0
  }
}

/** Look up a PubMed record by DOI when Crossref/OpenAlex miss (common for biomedical articles). */
export async function resolvePubMedByDoi(doi: string): Promise<CslItem | null> {
  const normalized = cleanDoi(doi)
  if (!/^10\.\d{4,}\//.test(normalized)) return null

  const params = new URLSearchParams({ db: 'pubmed', term: `${normalized}[doi]`, retmax: '1', retmode: 'json' })
  const data = await fetchJsonOrNull<PubMedSearchResponse>(`${EUTILS_BASE}/esearch.fcgi?${params.toString()}`)
  const pmid = data?.esearchresult?.idlist?.[0]
  return pmid ? resolvePmid(pmid) : null
}

/** Convert a PMCID (with or without leading "PMC") to a PMID via e-utilities elink. */
export async function pmcidToPmid(pmcid: string): Promise<string | null> {
  const cleaned = pmcid.replace(/^PMC/i, '')
  if (!/^\d+$/.test(cleaned)) return null

  const data = await fetchJsonOrNull<{
    linksets?: { linksetdbs?: { dbto: string; links: string[] }[] }[]
  }>(`${EUTILS_BASE}/elink.fcgi?dbfrom=pmc&db=pubmed&id=${cleaned}&retmode=json`)
  const pmid = data?.linksets?.[0]?.linksetdbs?.find((db) => db.dbto === 'pubmed')?.links?.[0]
  return pmid && /^\d+$/.test(pmid) ? pmid : null
}

export async function resolvePmcid(pmcid: string): Promise<CslItem | null> {
  const pmid = await pmcidToPmid(pmcid)
  return pmid ? resolvePmid(pmid) : null
}

export async function searchPubMed(item: CslItem, limit = 5): Promise<CslItem[]> {
  const term = buildPubMedSearchTerm(item)
  if (!term) return []

  const params = new URLSearchParams({ db: 'pubmed', term, retmax: String(limit), retmode: 'json' })
  const data = await fetchJsonOrNull<PubMedSearchResponse>(`${EUTILS_BASE}/esearch.fcgi?${params.toString()}`)
  const resolved: CslItem[] = []
  for (const pmid of data?.esearchresult?.idlist ?? []) {
    const entry = await resolvePmid(pmid)
    if (entry) resolved.push(entry)
  }
  return resolved
}

export async function findDoiByTitle(item: CslItem): Promise<CslItem | null> {
  if (!item.title) return null

  const candidates = await searchPubMed(item, 5)
  let bestMatch: CslItem | null = null
  let bestScore = 0
  const localYear = issuedYear(item)

  for (const candidate of candidates) {
    if (!candidate.DOI || !candidate.title) continue
    const candidateYear = issuedYear(candidate)
    if (localYear && candidateYear && Math.abs(localYear - candidateYear) > 1) continue

    const score = diceSimilarity(item.title, candidate.title)
    if (score > bestScore && score >= 0.8) {
      bestScore = score
      bestMatch = candidate
    }
  }

  return bestMatch
}
