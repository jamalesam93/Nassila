import type { CslItem, ValidationIssue } from '../../types'

export interface StyleRule {
  id: string
  styleIds: string[] | '*'
  itemTypes: string[] | '*'
  validate: (item: CslItem, styleId: string) => ValidationIssue[]
}

let ruleIdCounter = 0
function makeIssue(
  citationId: string,
  severity: 'error' | 'warning' | 'info',
  field: string,
  message: string,
  autoFixable = false,
  suggestedFix?: string
): ValidationIssue {
  return { id: `rule-${++ruleIdCounter}`, citationId, severity, field, message, autoFixable, suggestedFix }
}

const isPreprint = (item: CslItem): boolean =>
  /\bpre-?print\b/i.test(item.genre ?? '') ||
  /(?:arxiv|biorxiv|medrxiv|research\s+square)/i.test(
    `${item['container-title'] ?? ''} ${item.publisher ?? ''} ${item.URL ?? ''}`
  )

const APA = ['apa-7th', 'apa-6th']
const WEB = ['webpage', 'post', 'post-weblog']
const GRAY = ['report', 'thesis', 'dataset', 'software', 'standard', 'manuscript', 'speech', 'broadcast', 'motion_picture', 'map', 'personal_communication']

function when(
  id: string,
  styleIds: string[] | '*',
  itemTypes: string[] | '*',
  missing: (item: CslItem) => boolean,
  severity: 'error' | 'warning' | 'info',
  field: string,
  message: string,
  autoFixable = false,
  suggestedFix?: string
): StyleRule {
  return {
    id,
    styleIds,
    itemTypes,
    validate: (item) => (missing(item) ? [makeIssue(item.id, severity, field, message, autoFixable, suggestedFix)] : [])
  }
}

export const STYLE_RULES: StyleRule[] = [
  when('required-title', '*', '*', (i) => !i.title, 'error', 'title', 'Missing title'),
  when('required-author', '*', '*', (i) => !i.author || i.author.length === 0, 'warning', 'author', 'No authors listed'),
  when('required-date', '*', ['article-journal', 'book', 'chapter', 'paper-conference', 'report', 'thesis'], (i) => !i.issued, 'warning', 'issued', 'Missing publication date'),
  when('journal-requires-container', '*', ['article-journal'], (i) => !i['container-title'], 'error', 'container-title', 'Journal article missing journal name'),
  when('book-requires-publisher', '*', ['book', 'chapter'], (i) => !i.publisher, 'warning', 'publisher', 'Missing publisher'),
  when('chapter-requires-container', '*', ['chapter'], (i) => !i['container-title'], 'warning', 'container-title', 'Book chapter missing book title'),
  when('report-requires-publisher', '*', ['report'], (i) => !i.publisher && !i.author?.some((a) => a.literal), 'warning', 'publisher', 'Report missing issuing organization/publisher'),
  when('report-url-recommended', '*', ['report'], (i) => !i.URL && !i.DOI, 'info', 'URL', 'Reports benefit from including a URL or DOI for retrieval', true, 'Lookup online'),
  when('thesis-requires-publisher', '*', ['thesis'], (i) => !i.publisher, 'warning', 'publisher', 'Thesis missing university/institution name'),
  when('thesis-requires-genre', '*', ['thesis'], (i) => !i.genre, 'info', 'genre', 'Thesis missing type (e.g., "PhD dissertation", "Master\'s thesis")'),
  when('thesis-url-recommended', '*', ['thesis'], (i) => !i.URL && !i.DOI, 'info', 'URL', 'Theses benefit from including a repository URL or DOI', true, 'Lookup online'),
  when('webpage-requires-url', '*', WEB, (i) => !i.URL, 'error', 'URL', 'Web resource missing URL'),
  when('webpage-requires-accessed', '*', WEB, (i) => !i.accessed, 'warning', 'accessed', 'Web resource should include access/retrieval date'),
  when('webpage-container-or-publisher', '*', WEB, (i) => !i['container-title'] && !i.publisher, 'info', 'container-title', 'Web resource should include website name or publisher'),
  when('conference-requires-event-or-container', '*', ['paper-conference'], (i) => !i['event-title'] && !i['container-title'], 'warning', 'event-title', 'Conference paper missing conference/proceedings name'),
  when('patent-requires-number', '*', ['patent'], (i) => !i['citation-number'] && !i.number, 'warning', 'number', 'Patent missing patent number'),
  when('patent-requires-authority', '*', ['patent'], (i) => !i.authority, 'info', 'authority', 'Patent missing issuing authority/office'),
  when('legislation-requires-number', '*', ['legislation', 'bill', 'regulation'], (i) => !i['citation-number'] && !i.number, 'warning', 'number', 'Legislation missing statute/bill number'),
  when('legal-case-requires-authority', '*', ['legal_case'], (i) => !i.authority, 'info', 'authority', 'Legal case missing court name'),
  when('dataset-requires-url-or-doi', '*', ['dataset'], (i) => !i.URL && !i.DOI, 'error', 'URL', 'Dataset missing URL or DOI for data access', true, 'Lookup online'),
  when('dataset-requires-publisher', '*', ['dataset'], (i) => !i.publisher, 'info', 'publisher', 'Dataset missing repository/publisher name'),
  when('software-requires-version', '*', ['software'], (i) => !i.version, 'info', 'version', 'Software missing version number'),
  when('software-requires-url-or-doi', '*', ['software'], (i) => !i.URL && !i.DOI, 'warning', 'URL', 'Software missing URL or DOI', true, 'Lookup online'),
  when('standard-requires-number', '*', ['standard'], (i) => !i['citation-number'] && !i.number, 'warning', 'number', 'Standard missing standard number (e.g., ISO 9001)'),
  when('broadcast-requires-publisher', '*', ['broadcast', 'motion_picture'], (i) => !i.publisher, 'info', 'publisher', 'Missing network/studio/distributor name'),
  when('manuscript-requires-genre', '*', ['manuscript'], (i) => !i.genre, 'info', 'genre', 'Manuscript missing type description (e.g., "Unpublished manuscript")'),
  when('doi-format', '*', '*', (i) => Boolean(i.DOI && !/^10\.\d{4,}\//.test(i.DOI)), 'error', 'DOI', 'Invalid DOI format', true, 'DOI should start with "10."'),
  when('url-format', '*', '*', (i) => Boolean(i.URL && !/^https?:\/\//i.test(i.URL)), 'warning', 'URL', 'URL should start with http:// or https://', true, 'Add https://'),
  {
    id: 'year-range',
    styleIds: '*',
    itemTypes: '*',
    validate: (item) => {
      const year = item.issued?.['date-parts']?.[0]?.[0]
      if (year != null && (year < 1450 || year > new Date().getFullYear() + 2)) {
        return [makeIssue(item.id, 'warning', 'issued', `Unusual year: ${year}`, false)]
      }
      return []
    }
  },
  when('page-format', '*', '*', (i) => Boolean(i.page && /[\u2013\u2014]/.test(i.page)), 'info', 'page', 'Page range uses special dashes; will be normalized', true, 'Use standard hyphen'),
  when('apa-doi-recommended', APA, ['article-journal'], (i) => !isPreprint(i) && !i.DOI, 'info', 'DOI', 'APA recommends including DOI for journal articles', true, 'Lookup online'),
  when('apa-volume-required', APA, ['article-journal'], (i) => !isPreprint(i) && !i.volume, 'warning', 'volume', 'APA: missing volume number for journal article', true, 'Lookup online'),
  when('apa-report-number', APA, ['report'], (i) => !i['citation-number'] && !i.number, 'info', 'number', 'APA: include report number when available (e.g., "Report No. 42")'),
  when('apa-thesis-university', APA, ['thesis'], (i) => !i.publisher, 'warning', 'publisher', 'APA: thesis must include university name'),
  when('apa-thesis-type', APA, ['thesis'], (i) => !i.genre, 'warning', 'genre', 'APA: specify thesis type in brackets (e.g., "Doctoral dissertation", "Master\'s thesis")'),
  when('apa-webpage-retrieval', ['apa-7th'], WEB, (i) => !i.URL, 'error', 'URL', 'APA 7th: web references must include URL'),
  when('apa-dataset-brackets', APA, ['dataset'], (i) => !i.genre, 'info', 'genre', 'APA: datasets should be labeled [Data set] after the title'),
  when('apa-software-brackets', APA, ['software'], (i) => !i.genre, 'info', 'genre', 'APA: software should be labeled [Computer software] after the title'),
  when('ieee-abbreviated-journal', ['ieee'], ['article-journal'], (i) => Boolean(i['container-title'] && !i['container-title-short'] && i['container-title'].length > 30), 'info', 'container-title', 'IEEE style prefers abbreviated journal names', true, 'Add journal abbreviation'),
  when('gray-lit-url-recommended', '*', GRAY, (i) => !i.URL && !i.DOI, 'info', 'URL', 'Gray literature: including a URL strengthens retrieval and verification', true, 'Lookup online')
]
