// Bundled CSL style definitions built from compact style specs (25 styles).

interface StyleSpec {
  id: string
  name: string
  cls?: 'in-text' | 'note'
  styleAttr?: string
  macros: string
  cite: string
  bibAttr?: string
  bibSort: string
  bibLayout: string
}

function buildCslXml(s: StyleSpec): string {
  const cls = s.cls ?? 'in-text'
  const extra = s.styleAttr ? ` ${s.styleAttr}` : ''
  const ba = s.bibAttr ? ` ${s.bibAttr}` : ''
  return `<?xml version="1.0" encoding="utf-8"?>
<style xmlns="http://purl.org/net/xbiblio/csl" class="${cls}" version="1.0"${extra}>
  <info><title>${s.name}</title><id>${s.id}</id></info>
  ${s.macros}
  <citation${s.cite}</citation>
  <bibliography${ba}><sort>${s.bibSort}</sort><layout suffix=".">${s.bibLayout}</layout></bibliography>
</style>`
}

const AY_SORT = '<key macro="author"/><key macro="year"/>'
const NUM_SORT = '<key variable="citation-number"/>'
const AY_CITE = (etAlMin: number, delim = ', ', disambig = '') =>
  ` et-al-min="${etAlMin}" et-al-use-first="1"${disambig}><sort>${AY_SORT}</sort><layout prefix="(" suffix=")" delimiter="; "><group delimiter="${delim}"><text macro="author"/><text macro="year"/></group></layout>`
const NUM_CITE = (layout: string) =>
  ` collapse="citation-number"><sort>${NUM_SORT}</sort><layout ${layout}><text variable="citation-number"/></layout>`
const AUTHOR = (attrs: string, tail = '') => `<macro name="author"><names variable="author"><name ${attrs}/>${tail}</names></macro>`
const YEAR = (attrs = '') => `<macro name="year"><date variable="issued"${attrs}><date-part name="year"/></date></macro>`
const DATE = (attrs = '', inner = '<date-part name="year"/>') => `<macro name="date"><date variable="issued"${attrs}>${inner}</date></macro>`
const TITLE_CHOOSE = (types: string, quotes = false) =>
  `<macro name="title"><choose><if type="${types}" match="any"><text variable="title"${quotes ? ' quotes="true"' : ''}/></if><else><text variable="title" font-style="italic"/></else></choose></macro>`
const CONT = (attrs = 'font-style="italic"') => `<macro name="container"><text variable="container-title" ${attrs}/></macro>`

const STYLE_SPECS: StyleSpec[] = [
  {
    id: 'apa-7th',
    name: 'APA 7th Edition',
    styleAttr: 'demote-non-dropping-particle="never"',
    macros: `${AUTHOR('and="symbol" delimiter=", " delimiter-precedes-last="contextual" initialize-with=". " name-as-sort-order="first"', '<et-al font-style="italic"/><substitute><names variable="editor"/><text variable="title"/></substitute>')}<macro name="year"><group prefix="(" suffix=")"><date variable="issued"><date-part name="year"/></date></group></macro>${TITLE_CHOOSE('article-journal chapter paper-conference')}${CONT()}<macro name="locators"><group><text variable="volume" font-style="italic"/><text variable="issue" prefix="(" suffix=")"/></group></macro>`,
    cite: AY_CITE(3, ', ', ' disambiguate-add-year-suffix="true"'),
    bibAttr: 'hanging-indent="true" et-al-min="21" et-al-use-first="19" entry-spacing="0" line-spacing="2"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=" "><text macro="author" suffix="."/><text macro="year"/><text macro="title" suffix="."/><text macro="container" suffix=","/><text macro="locators" suffix=","/><text variable="page"/></group>'
  },
  {
    id: 'apa-6th',
    name: 'APA 6th Edition',
    macros: `${AUTHOR('and="symbol" delimiter=", " delimiter-precedes-last="contextual" initialize-with=". " name-as-sort-order="first"', '<et-al font-style="italic"/>')}<macro name="year"><group prefix="(" suffix=")"><date variable="issued"><date-part name="year"/></date></group></macro>${TITLE_CHOOSE('article-journal chapter')}${CONT()}`,
    cite: AY_CITE(6, ', ', ' disambiguate-add-year-suffix="true"'),
    bibAttr: 'hanging-indent="true" et-al-min="8" et-al-use-first="6" entry-spacing="0" line-spacing="2"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=" "><text macro="author" suffix="."/><text macro="year"/><text macro="title" suffix="."/><text macro="container" suffix=","/><group font-style="italic"><text variable="volume"/></group><text variable="issue" prefix="(" suffix="),"/><text variable="page"/></group>'
  },
  {
    id: 'ama-11th',
    name: 'American Medical Association (AMA) 11th Edition',
    macros: `${AUTHOR('sort-separator=" " initialize-with="" name-as-sort-order="all" delimiter=", " delimiter-precedes-last="always"')}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short" strip-periods="true"')}${DATE()}`,
    cite: NUM_CITE('delimiter="," vertical-align="sup"'),
    bibAttr: 'et-al-min="7" et-al-use-first="3" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=". "><text macro="author"/><text macro="title"/><group><text macro="container"/><group prefix=". "><text macro="date"/></group><group prefix=";"><text variable="volume"/><text variable="issue" prefix="(" suffix=")"/></group><text variable="page" prefix=":"/></group></group>'
  },
  {
    id: 'acs',
    name: 'American Chemical Society (ACS)',
    macros: `${AUTHOR('initialize-with=". " delimiter="; " name-as-sort-order="all" delimiter-precedes-last="always"')}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short"')}${DATE(' font-weight="bold"')}`,
    cite: NUM_CITE('prefix="(" suffix=")" delimiter=", " vertical-align="sup"'),
    bibAttr: 'second-field-align="flush" entry-spacing="0"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" prefix="(" suffix=") "/><group delimiter=" "><text macro="author"/><text macro="title" suffix="."/><text macro="container"/><text macro="date" suffix=","/><group font-style="italic"><text variable="volume"/></group><text variable="issue" prefix="(" suffix="),"/><text variable="page"/></group>'
  },
  {
    id: 'aps',
    name: 'American Physical Society (APS)',
    macros: `${AUTHOR('initialize-with=". " delimiter=", " and="text"')}<macro name="title"><text variable="title"/></macro>${CONT('form="short"')}${DATE(' prefix="(" suffix=")"')}`,
    cite: NUM_CITE('prefix="[" suffix="]" delimiter=","'),
    bibAttr: 'second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" prefix="[" suffix="] "/><group delimiter=", "><text macro="author"/><text macro="container"/><group font-weight="bold"><text variable="volume"/></group><text variable="page"/><text macro="date"/></group>'
  },
  {
    id: 'asa',
    name: 'American Sociological Association (ASA) 6th Edition',
    macros: `${AUTHOR('and="text" delimiter=", " name-as-sort-order="first"')}${YEAR()}<macro name="title"><text variable="title"/></macro>${CONT()}`,
    cite: AY_CITE(4, ' '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="year"/><text macro="title" quotes="true"/><group><text macro="container"/><group prefix=" "><text variable="volume"/><text variable="issue" prefix="(" suffix=")"/></group><text variable="page" prefix=":"/></group></group>'
  },
  {
    id: 'acm',
    name: 'ACM (Association for Computing Machinery)',
    macros: `${AUTHOR('and="text" delimiter=", " initialize-with=". "')}${YEAR()}<macro name="title"><text variable="title"/></macro>${CONT()}`,
    cite: NUM_CITE('prefix="[" suffix="]" delimiter=", "'),
    bibAttr: 'hanging-indent="true" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" prefix="[" suffix="] "/><group delimiter=". "><text macro="author"/><text macro="year"/><text macro="title"/><group delimiter=" "><text macro="container"/><group><text variable="volume" font-style="italic"/><text variable="issue" prefix=", " suffix=" "/></group><text macro="year" prefix="(" suffix=")"/><text variable="page" prefix=", "/></group></group>'
  },
  {
    id: 'annual-reviews',
    name: 'Annual Reviews',
    macros: `${AUTHOR('initialize-with="" name-as-sort-order="all" sort-separator=" " delimiter=", " delimiter-precedes-last="always"')}${YEAR()}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short"')}`,
    cite: NUM_CITE('prefix="(" suffix=")" delimiter=", "'),
    bibAttr: 'second-field-align="flush" et-al-min="7" et-al-use-first="6"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=" "><text macro="author" suffix="."/><text macro="year" suffix="."/><text macro="title" suffix="."/><text macro="container"/><text variable="volume" font-style="italic" suffix=":"/><text variable="page"/></group>'
  },
  {
    id: 'bluebook',
    name: 'Bluebook (Legal Citation, 21st ed.)',
    cls: 'note',
    macros: `${AUTHOR('delimiter=", " and="symbol"')}<macro name="title"><text variable="title" font-style="italic"/></macro>${CONT('font-variant="small-caps"')}${DATE(' prefix="(" suffix=")"')}`,
    cite: '><layout suffix="." delimiter="; "><group delimiter=", "><text macro="author"/><text macro="title"/><group><text variable="volume" suffix=" "/><text macro="container"/><text variable="page" prefix=" "/></group><text macro="date"/></group></layout>',
    bibAttr: 'hanging-indent="true"',
    bibSort: '<key macro="author"/>',
    bibLayout: '<group delimiter=", "><text macro="author"/><text macro="title"/><group><text variable="volume" suffix=" "/><text macro="container"/><text variable="page" prefix=" "/></group><text macro="date"/></group>'
  },
  {
    id: 'bmj',
    name: 'BMJ (British Medical Journal)',
    macros: `${AUTHOR('sort-separator=" " initialize-with="" name-as-sort-order="all" delimiter=", " delimiter-precedes-last="always"')}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short"')}${DATE()}`,
    cite: NUM_CITE('delimiter=" " vertical-align="sup"'),
    bibAttr: 'et-al-min="4" et-al-use-first="3" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=" "/><group delimiter=" "><text macro="author" suffix="."/><text macro="title" suffix="."/><text macro="container"/><text macro="date"/><group prefix=";"><text variable="volume"/></group><text variable="page" prefix=":"/></group>'
  },
  {
    id: 'cell',
    name: 'Cell',
    macros: `${AUTHOR('initialize-with="." delimiter=", " and="text" name-as-sort-order="first"')}${YEAR(' prefix="(" suffix=")"')}<macro name="title"><text variable="title"/></macro>${CONT()}`,
    cite: AY_CITE(3, ', '),
    bibAttr: 'hanging-indent="true" et-al-min="11" et-al-use-first="10"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=" "><text macro="author"/><text macro="year" suffix="."/><text macro="title" suffix="."/><text macro="container"/><group font-style="italic"><text variable="volume"/></group><text variable="page" prefix=", "/></group>'
  },
  {
    id: 'chicago-author-date',
    name: 'Chicago Manual of Style (Author-Date, 17th ed.)',
    macros: `${AUTHOR('and="text" delimiter=", " delimiter-precedes-last="contextual" name-as-sort-order="first"')}${YEAR()}${TITLE_CHOOSE('article-journal chapter', true)}${CONT()}`,
    cite: AY_CITE(4, ', ', ' disambiguate-add-year-suffix="true"'),
    bibAttr: 'hanging-indent="true" et-al-min="11" et-al-use-first="7" entry-spacing="0"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="year"/><text macro="title"/><text macro="container"/></group><group prefix=" "><text variable="volume"/><text variable="issue" prefix=" (" suffix=")"/><text variable="page" prefix=": "/></group>'
  },
  {
    id: 'chicago-note',
    name: 'Chicago Manual of Style (Notes-Bibliography, 17th ed.)',
    cls: 'note',
    macros: `${AUTHOR('and="text" delimiter=", "')}${TITLE_CHOOSE('article-journal chapter', true)}${CONT()}${DATE()}`,
    cite: '><layout suffix="." delimiter="; "><group delimiter=", "><text macro="author"/><text macro="title"/><text macro="container"/><group><text variable="volume"/><text variable="issue" prefix=", no. "/></group><text macro="date"/><text variable="page"/></group></layout>',
    bibAttr: 'hanging-indent="true"',
    bibSort: '<key macro="author"/><key macro="date"/>',
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="title"/><text macro="container"/></group><group prefix=" "><text variable="volume"/><text variable="issue" prefix=", no. "/></group><text macro="date" prefix=" (" suffix=")"/><text variable="page" prefix=": "/>'
  },
  {
    id: 'cse-name-year',
    name: 'Council of Science Editors (CSE) - Name-Year',
    macros: `${AUTHOR('sort-separator=" " initialize-with="" name-as-sort-order="all" delimiter=", " delimiter-precedes-last="always"')}${YEAR()}<macro name="title"><text variable="title"/></macro>${CONT('form="short" strip-periods="true"')}`,
    cite: AY_CITE(3, ' '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="year"/><text macro="title"/><group><text macro="container"/><text variable="volume" prefix=". "/><text variable="issue" prefix="(" suffix=")"/><text variable="page" prefix=":"/></group></group>'
  },
  {
    id: 'elsevier-harvard',
    name: 'Elsevier - Harvard (With Titles)',
    macros: `${AUTHOR('and="text" delimiter=", " initialize-with="." name-as-sort-order="first"')}${YEAR()}<macro name="title"><text variable="title"/></macro>${CONT()}`,
    cite: AY_CITE(3, ', '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=", "><text macro="author"/><text macro="year"/><text macro="title"/><text macro="container"/><text variable="volume"/><text variable="page" prefix="pp. "/></group>'
  },
  {
    id: 'harvard',
    name: 'Harvard',
    macros: `${AUTHOR('and="text" delimiter=", " delimiter-precedes-last="never" initialize-with="." name-as-sort-order="first"')}${YEAR(' prefix="(" suffix=")"')}<macro name="title"><text variable="title" font-style="italic"/></macro>`,
    cite: AY_CITE(4, ' '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=" "><text macro="author"/><text macro="year"/><text macro="title" suffix=","/><text variable="container-title" font-style="italic" suffix=","/><group><text variable="volume"/><text variable="issue" prefix="(" suffix=")"/></group><text variable="page" prefix="pp. "/></group>'
  },
  {
    id: 'ieee',
    name: 'IEEE',
    macros: `${AUTHOR('initialize-with=". " delimiter=", " and="text"')}${TITLE_CHOOSE('article-journal', true)}${CONT('font-style="italic" form="short"')}<macro name="locators"><group delimiter=", "><group><text term="volume" form="short" suffix=" "/><text variable="volume"/></group><group><text term="issue" form="short" suffix=" "/><text variable="issue"/></group><group><text term="page" form="short" suffix=" "/><text variable="page"/></group></group></macro>${DATE('', '<date-part name="month" form="short" suffix=" "/><date-part name="year"/>')}`,
    cite: NUM_CITE('prefix="[" suffix="]" delimiter="], ["'),
    bibAttr: 'entry-spacing="0" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" prefix="[" suffix="]"/><group delimiter=", "><text macro="author"/><text macro="title"/><text macro="container"/><text macro="locators"/><text macro="date"/></group>'
  },
  {
    id: 'mla-9th',
    name: 'MLA 9th Edition',
    macros: `${AUTHOR('name-as-sort-order="first" and="text" delimiter=", " delimiter-precedes-last="always"')}${TITLE_CHOOSE('article-journal chapter', true)}${CONT()}`,
    cite: '><layout prefix="(" suffix=")" delimiter="; "><group delimiter=" "><names variable="author"><name form="short" and="text" delimiter=", "/></names><text variable="page"/></group></layout>',
    bibAttr: 'hanging-indent="true" entry-spacing="0" line-spacing="2"',
    bibSort: '<key macro="author"/>',
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="title"/><text macro="container"/></group><group prefix=", "><text term="volume" form="short" suffix=" "/><text variable="volume"/><text variable="issue" prefix=", " form="short" suffix=" "/></group><date variable="issued" prefix=", "><date-part name="year"/></date><text variable="page" prefix=", pp. "/>'
  },
  {
    id: 'nature',
    name: 'Nature',
    macros: `${AUTHOR('sort-separator=", " initialize-with=". " and="symbol" delimiter=", " delimiter-precedes-last="never"')}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short"')}${DATE(' prefix="(" suffix=")"')}`,
    cite: NUM_CITE('vertical-align="sup" delimiter=","'),
    bibAttr: 'et-al-min="6" et-al-use-first="1" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=" "><text macro="author"/><text macro="title" suffix="."/><text macro="container"/><group font-weight="bold"><text variable="volume"/></group><text variable="page" prefix=", "/><text macro="date"/></group>'
  },
  {
    id: 'plos',
    name: 'PLOS (Public Library of Science)',
    macros: `${AUTHOR('name-as-sort-order="all" sort-separator=" " initialize-with="" delimiter=", " delimiter-precedes-last="always"')}<macro name="title"><text variable="title"/></macro>${CONT()}${DATE()}`,
    cite: NUM_CITE('prefix="[" suffix="]" delimiter=","'),
    bibAttr: 'et-al-min="7" et-al-use-first="6" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=" "><text macro="author" suffix="."/><text macro="title" suffix="."/><text macro="container" suffix="."/><text macro="date" suffix=";"/><text variable="volume"/><text variable="issue" prefix="(" suffix=")"/><text variable="page" prefix=": "/></group>'
  },
  {
    id: 'rsc',
    name: 'Royal Society of Chemistry (RSC)',
    macros: `${AUTHOR('initialize-with=". " delimiter=", " and="text" name-as-sort-order="first"')}<macro name="title"><text variable="title"/></macro>${CONT()}${DATE()}`,
    cite: NUM_CITE('vertical-align="sup" delimiter=","'),
    bibAttr: 'second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=" "/><group delimiter=", "><text macro="author"/><text macro="container"/><text macro="date"/><group font-weight="bold"><text variable="volume"/></group><text variable="page"/></group>'
  },
  {
    id: 'science',
    name: 'Science (AAAS)',
    macros: `${AUTHOR('initialize-with=". " delimiter=", " name-as-sort-order="all"')}<macro name="title"><text variable="title"/></macro>${CONT('font-style="italic" form="short"')}${DATE(' prefix="(" suffix=")"')}`,
    cite: ` collapse="citation-number"><sort>${NUM_SORT}</sort><layout prefix="(" suffix=")" delimiter=", "><text variable="citation-number" font-style="italic"/></layout>`,
    bibAttr: 'et-al-min="6" et-al-use-first="1" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=", "><text macro="author"/><text macro="title"/><text macro="container"/><group font-weight="bold"><text variable="volume"/></group><text variable="page"/><text macro="date"/></group>'
  },
  {
    id: 'springer-basic-author-date',
    name: 'Springer - Basic (Author-Date)',
    macros: `${AUTHOR('and="text" delimiter=", " initialize-with="" name-as-sort-order="all"')}${YEAR(' prefix="(" suffix=")"')}<macro name="title"><text variable="title"/></macro>${CONT()}`,
    cite: AY_CITE(3, ' '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=" "><text macro="author"/><text macro="year"/><text macro="title" suffix="."/><text macro="container"/><text variable="volume" prefix=" "/><text variable="page" prefix=":"/></group>'
  },
  {
    id: 'turabian-author-date',
    name: 'Turabian 9th Edition (Author-Date)',
    macros: `${AUTHOR('and="text" delimiter=", " name-as-sort-order="first"')}${YEAR()}${TITLE_CHOOSE('article-journal chapter', true)}${CONT()}`,
    cite: AY_CITE(4, ', '),
    bibAttr: 'hanging-indent="true"',
    bibSort: AY_SORT,
    bibLayout: '<group delimiter=". "><text macro="author"/><text macro="year"/><text macro="title"/><text macro="container"/></group><group prefix=" "><text variable="volume"/><text variable="issue" prefix=", no. "/></group><text variable="page" prefix=": "/>'
  },
  {
    id: 'vancouver',
    name: 'Vancouver',
    macros: `${AUTHOR('sort-separator=" " initialize-with="" name-as-sort-order="all" delimiter=", " delimiter-precedes-last="always"')}<macro name="title"><text variable="title"/></macro>${CONT('form="short" strip-periods="true"')}${DATE()}`,
    cite: NUM_CITE('delimiter="," vertical-align="sup"'),
    bibAttr: 'et-al-min="7" et-al-use-first="6" second-field-align="flush"',
    bibSort: NUM_SORT,
    bibLayout: '<text variable="citation-number" suffix=". "/><group delimiter=". "><text macro="author"/><text macro="title"/><group delimiter=". "><text macro="container"/><group delimiter=";"><text macro="date"/><group><text variable="volume"/><text variable="issue" prefix="(" suffix=")"/></group></group><text variable="page" prefix=":"/></group></group>'
  }
]

const ALL_STYLES: Record<string, string> = Object.fromEntries(STYLE_SPECS.map((s) => [s.id, buildCslXml(s)]))

export const BUNDLED_STYLES: Record<string, string> = Object.fromEntries(
  ['apa-7th', 'ieee', 'vancouver', 'chicago-author-date', 'harvard', 'mla-9th', 'nature'].map((id) => [id, ALL_STYLES[id]!])
)

export function getStyleXml(styleId: string): string | null {
  return ALL_STYLES[styleId] ?? null
}

export function listBundledStyles(): { id: string; name: string }[] {
  return STYLE_SPECS.map(({ id, name }) => ({ id, name }))
}
