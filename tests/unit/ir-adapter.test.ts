import { describe, expect, it, vi } from 'vitest'
import {
  bibEntriesFromDocumentIr,
  cslItemFromIrEntry,
  hasUnmatchedCitations,
  mappingsFromDocumentIr
} from '../../src/engine/manuscript/ir-adapter'
import { runManuscriptAudit, type ManuscriptAuditServices } from '../../src/engine/manuscript/audit-runner'
import { buildSimpleIr } from '../fixtures/ir-fixture'

describe('ir-adapter (maktab-cite + maktab-embed wiring)', () => {
  it('maps Rust CslEntryIr including Hijri years and authors to CslItem', () => {
    const item = cslItemFromIrEntry(
      {
        key: '1',
        raw: 'أحمد، محمد (١٤٤٤). دراسة مقارنة. مجلة العلوم، 5(2)، 10-20.',
        block_id: 2,
        csl: {
          entry_type: 'article-journal',
          authors: [{ family: 'أحمد', given: 'محمد' }],
          year: '١٤٤٤',
          is_hijri: true,
          title: 'دراسة مقارنة',
          container_title: 'مجلة العلوم',
          volume: '5',
          issue: '2',
          pages: '10-20'
        }
      },
      0
    )
    expect(item.id).toBe('1')
    expect(item.title).toBe('دراسة مقارنة')
    expect(item.issued?.['date-parts']).toEqual([[1444]])
    expect(item.issued?.raw).toBe('١٤٤٤')
    expect(item.author).toEqual([{ family: 'أحمد', given: 'محمد' }])
  })

  it('uses exact UTF-16 citation spans for Arabic body text without UTF-8 byte drift', () => {
    const body = 'تشير الدراسات العربية [١] إلى نتيجة مهمة.'
    const rawCit = '[١]'
    const start = body.indexOf(rawCit)
    const end = start + rawCit.length
    const ir = buildSimpleIr({
      bodyParagraphs: [body],
      citations: [{ kind: 'numeric_bracket', raw: rawCit, block_id: 0, start: 0, end: 0, numbers: [1] }],
      citationMappings: [{ citation_index: 0, matched_keys: ['1'] }],
      references: [{ key: '1', raw: 'أحمد (2022). دراسة.', title: 'دراسة', year: '2022' }]
    })

    const mappings = mappingsFromDocumentIr(ir, [[start, end]])
    expect(mappings).toHaveLength(1)
    expect(body.slice(mappings[0]!.citation.start, mappings[0]!.citation.end)).toBe(rawCit)
    expect(mappings[0]!.matchedBibKeys).toEqual(['1'])
  })

  it('maps IR citations against external Raqim library entries when bibliography override is active', () => {
    const ir = buildSimpleIr({
      bodyParagraphs: ['Evidence is reported (Smith, 2020).'],
      citations: [{ kind: 'author_year', raw: '(Smith, 2020)', block_id: 0, start: 21, end: 34, authors: ['Smith'], year: 2020 }]
    })
    const mappings = mappingsFromDocumentIr(ir, [[21, 34]], [
      { key: 'smith2020', raw: 'Smith A. (2020). Alpha study.' }
    ])
    expect(mappings[0]!.matchedBibKeys).toEqual(['smith2020'])
  })

  it('builds BibEntry[] directly from IR reference_sections without TS re-splitting', async () => {
    const ir = buildSimpleIr({
      references: [{ key: '1', raw: 'Doe J. (2021). Title.', title: 'Title', doi: '10.1000/xyz', year: '2021' }]
    })
    const entries = await bibEntriesFromDocumentIr(ir)
    expect(entries).toHaveLength(1)
    expect(entries[0]!.item?.DOI).toBe('10.1000/xyz')
  })

  it('invokes cross-script resolution & cached excerpt retrieval when enabled, and falls back gracefully on failure', async () => {
    const body = 'تؤكد الدراسة (سميث، 2020) هذا الأثر.'
    const unmatchedIr = buildSimpleIr({
      bodyParagraphs: [body],
      citations: [{ kind: 'author_year', raw: '(سميث، 2020)', block_id: 0, start: 0, end: 0, authors: ['سميث'], year: 2020 }],
      citationMappings: [],
      references: [{ key: '1', raw: 'Smith A. (2020). Clinical study.', title: 'Clinical study', year: '2020', authors: [{ family: 'Smith', given: 'A' }] }]
    })
    expect(hasUnmatchedCitations(unmatchedIr)).toBe(true)

    const resolvedIr = {
      ...unmatchedIr,
      citation_mappings: [{ citation_index: 0, matched_keys: ['1'] }]
    }
    const resolveCrossScript = vi.fn(async () => resolvedIr)
    const retrieveExcerpts = vi.fn(async () => {
      throw new Error('embed server offline')
    })

    const services: ManuscriptAuditServices = {
      appVersion: '3.0.2',
      resolveRegistry: vi.fn(async (item) => ({ source: 'openalex', canonical: { ...item, abstract: 'Clinical study confirms the effect in patients.' }, l1: { status: 'pass' } })),
      alignMetadata: vi.fn(async () => ({ l2: { status: 'pass' }, mismatchedFields: [] })),
      europePmcJats: vi.fn(async () => { throw new Error('unused') }),
      unpaywall: vi.fn(async () => { throw new Error('unused') }),
      fetchOaUrl: vi.fn(async () => ({ kind: 'unknown', blocked: true })),
      encryptionAvailable: () => true,
      llmChat: vi.fn(async () => JSON.stringify({ claims: [], overallVerdict: 'insufficient_evidence' })),
      loadSourceArtifact: vi.fn(async (a) => ({ status: 'missing' as const, artifact: a })),
      resolveCrossScript,
      retrieveExcerpts
    }

    const report = await runManuscriptAudit(
      {
        runId: 'embed-fallback-1',
        rawText: body,
        manuscriptSourceFormat: 'paste',
        referenceSource: 'manuscript',
        libraryCitations: [],
        userActionsByBibKey: {},
        networkStatus: 'online',
        template: { selectedId: 'none', strict: false, templates: [] },
        llm: { enabled: false, presetId: 'llamacpp', baseUrl: 'http://localhost:8080', model: 'test' },
        embed: { enabled: true, baseUrl: 'http://127.0.0.1:8090' },
        unpaywallEmail: '',
        documentIr: unmatchedIr,
        irBodyText: body,
        irCitationSpans: [[13, 25]]
      },
      services,
      { signal: new AbortController().signal }
    )

    expect(resolveCrossScript).toHaveBeenCalledTimes(1)
    expect(retrieveExcerpts).toHaveBeenCalledTimes(1)
    expect(report.findings).toHaveLength(1)
    expect(report.findings[0]!.citeSites?.[0]?.sourceExcerpt).toContain('Clinical study confirms')
  })
})
